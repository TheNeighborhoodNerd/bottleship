//! Database checks (0.0.5): Status signs in to a database and asks it one
//! fixed harmless question (`SELECT 1` for PostgreSQL). There is no free
//! question to type, and the form advises an account with no rights.
//!
//! - The address is looked up once and passed through [`crate::fetch::vet`];
//!   the connection goes to that address, and the name is kept only for the
//!   certificate check. The check's own time limit covers connecting,
//!   signing in and the question together.
//! - The password is kept sealed (see [`crate::auth::CheckSealer`], tied to
//!   the check's address) and opened only for the moment of the check. It is
//!   never in an address, a log, an export or an error: what the driver says
//!   is never kept, only a short code of Bottleship's own ([`Why`]).

use std::sync::OnceLock;
use std::time::Duration;

use tokio::net::TcpStream;

use super::probes::{DbKind, Login, Probe};
use super::why::Why;
use crate::auth::CheckSealer;

static SEALER: OnceLock<CheckSealer> = OnceLock::new();

/// Gives the checks the means to open passwords. Set once at start-up;
/// until then (and in tests) a check of a database that needs a password
/// finds none.
pub fn use_sealer(sealer: CheckSealer) {
    let _ = SEALER.set(sealer);
}

/// One database check: `Ok` when the database answered its question.
pub async fn check(probe: &Probe, login: Option<&Login>, wait: Duration) -> Result<(), Why> {
    let Probe::Database {
        kind,
        host,
        port,
        name,
        secure,
    } = probe
    else {
        return Err(Why::NoAnswer);
    };
    let Some(login) = login else {
        return Err(Why::DatabaseLogin);
    };
    let password = match &login.sealed {
        None => String::new(),
        Some(sealed) => SEALER
            .get()
            .and_then(|sealer| sealer.open(&probe.address(), sealed))
            .ok_or(Why::DatabaseLogin)?,
    };
    let until = tokio::time::Instant::now() + wait;
    let asked = Asked {
        host,
        port: *port,
        name,
        secure: *secure,
        user: &login.user,
        password: &password,
    };
    let result = match kind {
        DbKind::Postgres => tokio::time::timeout_at(until, postgres(&asked, until)).await,
        DbKind::MySql => tokio::time::timeout_at(until, mysql(&asked, until)).await,
        DbKind::Redis => tokio::time::timeout_at(until, redis(&asked, until)).await,
        DbKind::Mongo => tokio::time::timeout_at(until, mongodb(&asked, until)).await,
    };
    result.unwrap_or(Err(Why::NoAnswer))
}

struct Asked<'a> {
    host: &'a str,
    port: u16,
    name: &'a str,
    secure: bool,
    user: &'a str,
    password: &'a str,
}

/// Connects to the vetted address (the first one it has).
async fn connect(asked: &Asked<'_>, until: tokio::time::Instant) -> Result<TcpStream, Why> {
    let Ok(Ok(places)) =
        tokio::time::timeout_at(until, crate::fetch::vet(asked.host, asked.port)).await
    else {
        return Err(Why::NoAnswer);
    };
    match tokio::time::timeout_at(until, TcpStream::connect(&places[..])).await {
        Ok(Ok(stream)) => Ok(stream),
        _ => Err(Why::NoAnswer),
    }
}

/// MySQL and MariaDB (`SELECT 1`). The driver connects to the addresses
/// found here (it looks nothing up itself) and checks the certificate
/// against the name, with the roots this computer trusts, not the driver's
/// own bundle.
async fn mysql(asked: &Asked<'_>, until: tokio::time::Instant) -> Result<(), Why> {
    use mysql_async::prelude::Queryable;
    let Ok(Ok(places)) =
        tokio::time::timeout_at(until, crate::fetch::vet(asked.host, asked.port)).await
    else {
        return Err(Why::NoAnswer);
    };
    let mut builder = mysql_async::OptsBuilder::default()
        .ip_or_hostname(asked.host)
        .tcp_port(asked.port)
        .resolved_ips(Some(
            places
                .iter()
                .map(std::net::SocketAddr::ip)
                .collect::<Vec<_>>(),
        ))
        .user(Some(asked.user))
        .pass((!asked.password.is_empty()).then_some(asked.password))
        .prefer_socket(false);
    if !asked.name.is_empty() {
        builder = builder.db_name(Some(asked.name));
    }
    if asked.secure {
        let found = rustls_native_certs::load_native_certs();
        let roots: Vec<_> = found
            .certs
            .iter()
            .map(|cert| cert.to_vec().into())
            .collect();
        if roots.is_empty() {
            return Err(Why::NoAnswer);
        }
        builder = builder.ssl_opts(Some(
            mysql_async::SslOpts::default()
                .with_disable_built_in_roots(true)
                .with_root_certs(roots),
        ));
    }
    let sort = |error: mysql_async::Error| match error {
        mysql_async::Error::Server(said) => match said.code {
            // 1045: access denied for the account; 1044: for the database.
            1044 | 1045 => Why::DatabaseLogin,
            _ => Why::DatabaseQuestion,
        },
        _ => Why::NoAnswer,
    };
    let mut conn = mysql_async::Conn::new(builder).await.map_err(sort)?;
    let answered = conn.query_drop("SELECT 1").await;
    let _ = conn.disconnect().await;
    answered.map_err(|error| match sort(error) {
        Why::NoAnswer => Why::DatabaseQuestion,
        other => other,
    })
}

/// Gives the driver the addresses [`crate::fetch::vet`] found, whatever name
/// it asks for: it looks nothing up itself.
struct Vetted(Vec<std::net::SocketAddr>);

impl redis::io::AsyncDNSResolver for Vetted {
    fn resolve<'a, 'b: 'a>(
        &'a self,
        _host: &'b str,
        _port: u16,
    ) -> redis::RedisFuture<'a, Box<dyn Iterator<Item = std::net::SocketAddr> + Send + 'a>> {
        Box::pin(async move {
            Ok(Box::new(self.0.iter().copied())
                as Box<dyn Iterator<Item = std::net::SocketAddr> + Send>)
        })
    }
}

/// Redis (`PING`). The encrypted connection checks the certificate against
/// the name with the roots this computer trusts.
async fn redis(asked: &Asked<'_>, until: tokio::time::Instant) -> Result<(), Why> {
    let Ok(Ok(places)) =
        tokio::time::timeout_at(until, crate::fetch::vet(asked.host, asked.port)).await
    else {
        return Err(Why::NoAnswer);
    };
    let addr = if asked.secure {
        redis::ConnectionAddr::TcpTls {
            host: asked.host.to_string(),
            port: asked.port,
            insecure: false,
            tls_params: None,
        }
    } else {
        redis::ConnectionAddr::Tcp(asked.host.to_string(), asked.port)
    };
    let mut settings = redis::RedisConnectionInfo::default();
    if !asked.user.is_empty() {
        settings = settings.set_username(asked.user);
    }
    // The driver sends AUTH only when it has a password, so with an account
    // an empty one is given (an account set to `nopass` takes it; an account
    // that does not exist is refused). Without an account and with no
    // password there is no AUTH, for a server that has none.
    if !asked.password.is_empty() || !asked.user.is_empty() {
        settings = settings.set_password(asked.password);
    }
    if let Ok(number) = asked.name.parse::<i64>() {
        settings = settings.set_db(number);
    }
    let info = redis::IntoConnectionInfo::into_connection_info(addr)
        .map_err(|_| Why::NoAnswer)?
        .set_redis_settings(settings);
    let client = redis::Client::open(info).map_err(|_| Why::NoAnswer)?;
    let left = until.saturating_duration_since(tokio::time::Instant::now());
    let config = redis::AsyncConnectionConfig::new()
        .set_connection_timeout(Some(left))
        .set_response_timeout(Some(left))
        .set_dns_resolver(Vetted(places));
    let sort = |error: &redis::RedisError| match error.kind() {
        redis::ErrorKind::AuthenticationFailed => Why::DatabaseLogin,
        // No password given to a server that wants one, or a refused one.
        // (Looked at only to sort the answer, never kept.)
        _ if matches!(error.code(), Some("NOAUTH" | "WRONGPASS" | "NOPERM"))
            || error.to_string().contains("NOAUTH") =>
        {
            Why::DatabaseLogin
        }
        _ if error.is_io_error() || error.is_timeout() => Why::NoAnswer,
        _ => Why::DatabaseQuestion,
    };
    let mut connection = client
        .get_multiplexed_async_connection_with_config(&config)
        .await
        .map_err(|error| sort(&error))?;
    let answer: redis::RedisResult<String> = redis::cmd("PING").query_async(&mut connection).await;
    match answer {
        Ok(word) if word.eq_ignore_ascii_case("pong") => Ok(()),
        Ok(_) => Err(Why::DatabaseQuestion),
        Err(error) => Err(sort(&error)),
    }
}

/// MongoDB (SCRAM-SHA-256, then `ping`), with a small client of our own
/// (see [`super::mongo`] for why). The name is where the account is kept.
async fn mongodb(asked: &Asked<'_>, until: tokio::time::Instant) -> Result<(), Why> {
    let stream = connect(asked, until).await?;
    if asked.secure {
        let config = crate::fetch::https_config().map_err(|_| Why::NoAnswer)?;
        let name = rustls::pki_types::ServerName::try_from(asked.host.to_string())
            .map_err(|_| Why::NoAnswer)?;
        let mut tls = tokio_rustls::TlsConnector::from(config)
            .connect(name, stream)
            .await
            .map_err(|_| Why::NoAnswer)?;
        super::mongo::ping(&mut tls, asked.user, asked.password, asked.name).await
    } else {
        let mut stream = stream;
        super::mongo::ping(&mut stream, asked.user, asked.password, asked.name).await
    }
}

async fn postgres(asked: &Asked<'_>, until: tokio::time::Instant) -> Result<(), Why> {
    use tokio_postgres::tls::MakeTlsConnect;
    let stream = connect(asked, until).await?;
    let mut config = tokio_postgres::Config::new();
    config
        .user(asked.user)
        .password(asked.password)
        .application_name("Bottleship");
    if !asked.name.is_empty() {
        config.dbname(asked.name);
    }
    if asked.secure {
        config.ssl_mode(tokio_postgres::config::SslMode::Require);
        let roots = crate::fetch::https_config().map_err(|_| Why::NoAnswer)?;
        let mut make = tokio_postgres_rustls::MakeRustlsConnect::new((*roots).clone());
        let tls = <_ as MakeTlsConnect<TcpStream>>::make_tls_connect(&mut make, asked.host)
            .map_err(|_| Why::NoAnswer)?;
        question(&config, stream, tls).await
    } else {
        config.ssl_mode(tokio_postgres::config::SslMode::Disable);
        question(&config, stream, tokio_postgres::NoTls).await
    }
}

/// Signs in and asks `SELECT 1`.
async fn question<T>(config: &tokio_postgres::Config, stream: TcpStream, tls: T) -> Result<(), Why>
where
    T: tokio_postgres::tls::TlsConnect<TcpStream>,
    T::Stream: Send + 'static,
{
    let (client, connection) = config.connect_raw(stream, tls).await.map_err(|error| {
        match error.as_db_error() {
            // 28xxx: the account or its password isn't accepted.
            Some(said) if said.code().code().starts_with("28") => Why::DatabaseLogin,
            Some(_) => Why::DatabaseQuestion,
            None => Why::NoAnswer,
        }
    })?;
    // The connection is driven for as long as the question takes.
    let driver = tokio::spawn(async move {
        let _ = connection.await;
    });
    let answered = client.simple_query("SELECT 1").await;
    driver.abort();
    answered.map(|_| ()).map_err(|_| Why::DatabaseQuestion)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[tokio::test]
    async fn a_check_without_its_account_is_a_login_failure_not_a_panic() {
        let probe =
            crate::uptime::probes::database_from(DbKind::Postgres, "192.0.2.1", None, "", false)
                .unwrap();
        assert_eq!(
            check(&probe, None, Duration::from_secs(1)).await,
            Err(Why::DatabaseLogin)
        );
        // A password that can't be opened (no key given yet, or another
        // check's) is the same: never a connection with an empty password.
        let login = Login {
            user: "watch".into(),
            sealed: Some(vec![1, 2, 3]),
        };
        assert_eq!(
            check(&probe, Some(&login), Duration::from_secs(1)).await,
            Err(Why::DatabaseLogin)
        );
    }

    #[test]
    fn a_sealed_password_opens_only_for_its_own_checks_address() {
        let sealer = CheckSealer::for_tests();
        let sealed = sealer
            .seal("postgres://db.example.org:5432/app", "s3cret")
            .unwrap();
        assert_eq!(
            sealer
                .open("postgres://db.example.org:5432/app", &sealed)
                .as_deref(),
            Some("s3cret")
        );
        assert_eq!(
            sealer.open("postgres://db.example.org:5432/other", &sealed),
            None
        );
        // Nothing readable in what is kept.
        assert!(!sealed.windows(6).any(|part| part == b"s3cret"));
    }
}
