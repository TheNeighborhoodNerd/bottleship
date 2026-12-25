//! Bottleship's API (step 35, `f112`): JSON for outside programs with a
//! program token. Every request is checked with the one capability check
//! (`crate::capabilities::allowed`, holder `Token`), the same one plugins
//! go through. Something not granted and something that doesn't exist get
//! the same `403`, so targets can't be guessed. See `docs/API.md`.

// The early answers are whole responses, like the rest of Bottleship's pages.
#![allow(clippy::result_large_err)]

use axum::extract::Path;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value, json};

use crate::auth::AccountId;
use crate::capabilities::{Capability, Holder};
use crate::collections::{Changer, Collection, RowId};
use crate::tokens::{self, Program};
use crate::web::{Context, now};

/// A JSON answer with a status.
fn answer(status: StatusCode, body: Value) -> Response {
    let mut response = (status, body.to_string()).into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static(tokens::JSON_TYPE),
    );
    response
}

fn refused(status: StatusCode, why: &str) -> Response {
    let mut response = answer(status, json!({ "error": why }));
    if status == StatusCode::UNAUTHORIZED {
        response.headers_mut().insert(
            header::WWW_AUTHENTICATE,
            header::HeaderValue::from_static(tokens::CHALLENGE),
        );
    }
    response
}

fn not_granted() -> Response {
    refused(StatusCode::FORBIDDEN, tokens::API_NOT_GRANTED)
}

/// The program behind a request's token, or the answer to give.
async fn program(context: &Context, headers: &HeaderMap) -> Result<Program, Response> {
    let Some(token) = tokens::from_headers(headers) else {
        return Err(refused(StatusCode::UNAUTHORIZED, tokens::API_NO_TOKEN));
    };
    let (from, at) = (context.from, now());
    // Fast read-only check: if this address is already rate-limited and the
    // token is not a valid program token, answer 429 without opening a write
    // transaction.
    let probe = {
        let token = token.clone();
        context
            .state
            .db
            .read(move |db| {
                if !tokens::must_wait(db, from, at)? {
                    return Ok(false);
                }
                Ok(tokens::lookup_program(db, &token, at)?.is_none())
            })
            .await
    };
    match probe {
        Err(_) => {
            return Err(refused(
                StatusCode::SERVICE_UNAVAILABLE,
                tokens::API_TRY_LATER,
            ));
        }
        Ok(true) => {
            return Err(refused(StatusCode::TOO_MANY_REQUESTS, tokens::API_TOO_MANY));
        }
        Ok(false) => {}
    }
    let checked = context
        .state
        .db
        .call(move |db| {
            let transaction = db.transaction()?;
            let found = tokens::check_program(&transaction, &token, from, at)?;
            // A good token always works; only unknown ones are counted.
            let wait = if found.is_none() {
                let wait = tokens::must_wait(&transaction, from, at)?;
                if !wait {
                    tokens::wrong_guess(&transaction, from, at)?;
                }
                wait
            } else {
                false
            };
            transaction.commit()?;
            Ok((found, wait))
        })
        .await;
    match checked {
        Err(_) => Err(refused(
            StatusCode::SERVICE_UNAVAILABLE,
            tokens::API_TRY_LATER,
        )),
        Ok((_, true)) => Err(refused(StatusCode::TOO_MANY_REQUESTS, tokens::API_TOO_MANY)),
        Ok((None, false)) => Err(refused(StatusCode::UNAUTHORIZED, tokens::API_NO_TOKEN)),
        Ok((Some(program), _)) => Ok(program),
    }
}

/// Whether the program holds `capability` on `target`.
async fn granted(
    context: &Context,
    program: &Program,
    capability: Capability,
    target: &str,
) -> bool {
    crate::capabilities::check(
        &context.state.db,
        Holder::Token(program.token_id),
        capability,
        target.to_string(),
    )
    .await
    .unwrap_or(false)
}

/// `GET /api/v1/me`: the token's name and what it may do.
pub async fn me(context: Context, headers: HeaderMap) -> Response {
    let program = match program(&context, &headers).await {
        Ok(program) => program,
        Err(response) => return response,
    };
    let id = program.token_id;
    let grants = context
        .state
        .db
        .read(move |db| crate::capabilities::grants_of(db, &Holder::Token(id)))
        .await
        .unwrap_or_default();
    let grants: Vec<Value> = grants
        .iter()
        .map(|grant| json!({ "capability": grant.capability.key(), "target": grant.target }))
        .collect();
    answer(
        StatusCode::OK,
        json!({ "name": program.name, "grants": grants }),
    )
}

/// A collection a program may use with `capability`, or the answer to give.
async fn collection_for(
    context: &Context,
    headers: &HeaderMap,
    slug: &str,
    capability: Capability,
) -> Result<(Program, Collection), Response> {
    let program = program(context, headers).await?;
    if !granted(context, &program, capability, slug).await {
        return Err(not_granted());
    }
    match context.state.collections().by_slug(slug).await {
        Ok(Some(collection)) => Ok((program, collection)),
        Ok(None) => Err(not_granted()),
        Err(_) => Err(refused(
            StatusCode::SERVICE_UNAVAILABLE,
            tokens::API_TRY_LATER,
        )),
    }
}

/// `GET /api/v1/collections/{slug}/rows`.
pub async fn rows(Path(slug): Path<String>, context: Context, headers: HeaderMap) -> Response {
    let (_, collection) =
        match collection_for(&context, &headers, &slug, Capability::ReadCollection).await {
            Ok(found) => found,
            Err(response) => return response,
        };
    let Ok(rows) = context.state.collections().rows(collection.id).await else {
        return refused(StatusCode::SERVICE_UNAVAILABLE, tokens::API_TRY_LATER);
    };
    let fields: Vec<Value> = collection
        .fields
        .iter()
        .map(|field| json!({ "key": field.key, "label": field.label, "kind": field.kind.key() }))
        .collect();
    let rows: Vec<Value> = rows
        .iter()
        .map(
            |row| json!({ "id": row.id.get(), "values": row.values, "changed_at": row.changed_at }),
        )
        .collect();
    answer(
        StatusCode::OK,
        json!({ "collection": collection.slug, "name": collection.name, "fields": fields, "rows": rows }),
    )
}

/// `{"values": {"field": "typed text", …}}` from a request body.
fn typed_values(body: &[u8]) -> Option<Vec<(String, String)>> {
    let parsed: Value = serde_json::from_slice(body).ok()?;
    let values: &Map<String, Value> = parsed.get("values")?.as_object()?;
    values
        .iter()
        .map(|(key, value)| {
            let text = match value {
                Value::String(text) => text.clone(),
                Value::Number(number) => number.to_string(),
                Value::Bool(flag) => flag.to_string(),
                Value::Null => String::new(),
                _ => return None,
            };
            Some((key.clone(), text))
        })
        .collect()
}

fn changer(context: &Context, program: &Program) -> Changer {
    Changer {
        account: AccountId::new(program.made_by),
        from: context.from,
        via: Some(tokens::API_LOG_LABEL),
    }
}

fn refusal_words(refused: &crate::collections::CollectionRefused) -> String {
    tokens::collection_refusal(refused)
}

/// Values for this collection's fields only: an unknown key is refused
/// rather than ignored (a typo would otherwise empty a field on `PUT`).
fn known_values(collection: &Collection, body: &[u8]) -> Option<Vec<(String, String)>> {
    let typed = typed_values(body)?;
    typed
        .iter()
        .all(|(key, _)| collection.field(key).is_some())
        .then_some(typed)
}

/// `POST /api/v1/collections/{slug}/rows`: adds a row.
pub async fn add_row(
    Path(slug): Path<String>,
    context: Context,
    headers: HeaderMap,
    body: axum::body::Body,
) -> Response {
    let (program, collection) =
        match collection_for(&context, &headers, &slug, Capability::WriteCollection).await {
            Ok(found) => found,
            Err(response) => return response,
        };
    // Read only now, after the token (#131).
    let Ok(body) = axum::body::to_bytes(body, crate::web::routes::SCRIPT_BODY_LIMIT).await else {
        return refused(StatusCode::PAYLOAD_TOO_LARGE, tokens::API_BAD_BODY);
    };
    let Some(typed) = known_values(&collection, &body) else {
        return refused(StatusCode::UNPROCESSABLE_ENTITY, tokens::API_BAD_BODY);
    };
    let who = changer(&context, &program);
    match context
        .state
        .collections()
        .add_row(who, &collection, typed, false, now())
        .await
    {
        Err(_) => refused(StatusCode::SERVICE_UNAVAILABLE, tokens::API_TRY_LATER),
        Ok(Err(why)) => refused(StatusCode::UNPROCESSABLE_ENTITY, &refusal_words(&why)),
        Ok(Ok(row)) => answer(StatusCode::CREATED, json!({ "id": row.get() })),
    }
}

/// `PUT /api/v1/collections/{slug}/rows/{id}`: changes a row.
pub async fn change_row(
    Path((slug, id)): Path<(String, i64)>,
    context: Context,
    headers: HeaderMap,
    body: axum::body::Body,
) -> Response {
    let (program, collection) =
        match collection_for(&context, &headers, &slug, Capability::WriteCollection).await {
            Ok(found) => found,
            Err(response) => return response,
        };
    // Read only now, after the token (#131).
    let Ok(body) = axum::body::to_bytes(body, crate::web::routes::SCRIPT_BODY_LIMIT).await else {
        return refused(StatusCode::PAYLOAD_TOO_LARGE, tokens::API_BAD_BODY);
    };
    let Some(typed) = known_values(&collection, &body) else {
        return refused(StatusCode::UNPROCESSABLE_ENTITY, tokens::API_BAD_BODY);
    };
    let who = changer(&context, &program);
    match context
        .state
        .collections()
        .update_row(who, &collection, RowId::new(id), typed, now())
        .await
    {
        Err(_) => refused(StatusCode::SERVICE_UNAVAILABLE, tokens::API_TRY_LATER),
        Ok(Err(why)) => refused(StatusCode::UNPROCESSABLE_ENTITY, &refusal_words(&why)),
        Ok(Ok(false)) => not_granted(),
        Ok(Ok(true)) => answer(StatusCode::OK, json!({ "id": id })),
    }
}

/// `DELETE /api/v1/collections/{slug}/rows/{id}`.
pub async fn delete_row(
    Path((slug, id)): Path<(String, i64)>,
    context: Context,
    headers: HeaderMap,
) -> Response {
    let (program, collection) =
        match collection_for(&context, &headers, &slug, Capability::WriteCollection).await {
            Ok(found) => found,
            Err(response) => return response,
        };
    let who = changer(&context, &program);
    match context
        .state
        .collections()
        .delete_row(who, &collection, RowId::new(id), now())
        .await
    {
        Err(_) => refused(StatusCode::SERVICE_UNAVAILABLE, tokens::API_TRY_LATER),
        Ok(false) => not_granted(),
        Ok(true) => answer(StatusCode::OK, json!({ "deleted": id })),
    }
}

/// `GET /api/v1/connections/{id}/read`: the app's lines through its
/// integration, as a widget shows them. The connection's key never leaves
/// Bottleship.
pub async fn read_connection(
    Path(id): Path<i64>,
    context: Context,
    headers: HeaderMap,
) -> Response {
    let program = match program(&context, &headers).await {
        Ok(program) => program,
        Err(response) => return response,
    };
    if !granted(&context, &program, Capability::AskApp, &id.to_string()).await {
        return not_granted();
    }
    let sealer = context.state.auth.widget_sealer();
    let found = context
        .state
        .db
        .read(move |db| {
            let Some(reach) = crate::connections::target(db, &sealer, id)? else {
                return Ok(None);
            };
            let kind: Option<String> = rusqlite::OptionalExtension::optional(
                db.prepare(tokens::CONNECTION_KIND)?
                    .query_row([id], |row| row.get(0)),
            )?;
            let integration = match &kind {
                Some(kind) => crate::integrations::registry::find(db, kind)?,
                None => None,
            };
            Ok(Some((reach, integration)))
        })
        .await;
    let ((target, secret), integration) = match found {
        Ok(Some(found)) => found,
        Ok(None) => return not_granted(),
        Err(_) => return refused(StatusCode::SERVICE_UNAVAILABLE, tokens::API_TRY_LATER),
    };
    let secret = secret.ok().flatten();
    match crate::widgets::apps::read_from(integration.as_ref(), &target, secret.as_deref(), now())
        .await
    {
        Ok(lines) => {
            let lines: Vec<Value> = lines
                .iter()
                .map(|line| json!({ "main": line.main, "sub": line.sub, "at": line.at }))
                .collect();
            answer(StatusCode::OK, json!({ "lines": lines }))
        }
        Err(problem) => refused(
            StatusCode::BAD_GATEWAY,
            &tokens::refusal_text(&problem.to_stored()),
        ),
    }
}
