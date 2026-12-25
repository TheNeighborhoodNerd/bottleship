use super::*;
use crate::auth::{AccountId, EmailOnFile, LockReason, Role, SecondStep};

fn account(id: i64, name: &str, rank: Rank, email: Option<&str>, locked: bool) -> AccountListing {
    AccountListing {
        id: AccountId::new(id),
        username: name.to_string(),
        role: if matches!(rank, Rank::Admin | Rank::CoAdmin) {
            Role::Admin
        } else {
            Role::Member
        },
        rank,
        second_step: SecondStep::NotSetUp,
        groups: Vec::new(),
        owner: false,
        must_change_password: false,
        email: email.map(|address| EmailOnFile {
            address: address.to_string(),
            confirmed: true,
        }),
        external: None,
        access_until: None,
        locked: locked.then_some((1, LockReason::ByAdmin)),
        created_at: 1,
    }
}

fn people() -> (Vec<AccountListing>, HashMap<i64, i64>) {
    let accounts = vec![
        account(1, "sam", Rank::Admin, Some("sam@home.example"), false),
        account(2, "Robin", Rank::User, None, true),
        account(3, "alex", Rank::PowerUser, Some("a@home.example"), false),
        account(4, "Blake", Rank::User, None, false),
    ];
    let made = HashMap::from([(1, 100), (2, 400), (3, 200), (4, 300)]);
    (accounts, made)
}

fn names(slice: &Slice<'_>) -> Vec<String> {
    slice.rows.iter().map(|a| a.username.clone()).collect()
}

fn view(sort: Option<&str>, dir: Option<&str>) -> View {
    View::parse(None, sort, dir, None, None)
}

#[test]
fn no_choice_leaves_the_table_as_it_was() {
    let (accounts, made) = people();
    let slice = apply(&accounts, &made, &view(None, None));
    assert_eq!(names(&slice), ["sam", "Robin", "alex", "Blake"]);
    assert_eq!((slice.total, slice.page, slice.pages), (4, 1, 1));
}

#[test]
fn each_column_sorts_both_ways_and_names_ignore_case() {
    let (accounts, made) = people();
    let by = |key, dir| names(&apply(&accounts, &made, &view(Some(key), Some(dir))));
    assert_eq!(by("name", "up"), ["alex", "Blake", "Robin", "sam"]);
    assert_eq!(by("name", "down"), ["sam", "Robin", "Blake", "alex"]);
    assert_eq!(
        by("role", "up"),
        ["sam", "alex", "Robin", "Blake"],
        "equals keep their order"
    );
    assert_eq!(by("registered", "up"), ["sam", "alex", "Blake", "Robin"]);
    assert_eq!(by("registered", "down"), ["Robin", "Blake", "alex", "sam"]);
    assert_eq!(by("locked", "down")[0], "Robin");
}

#[test]
fn search_looks_at_names_and_email_addresses_without_case() {
    let (accounts, made) = people();
    let found = |text: &str| {
        names(&apply(
            &accounts,
            &made,
            &View::parse(Some(text), None, None, None, None),
        ))
    };
    assert_eq!(found("ROB"), ["Robin"]);
    assert_eq!(found("home.example"), ["sam", "alex"]);
    assert!(found("nobody").is_empty());
    assert_eq!(found("  ").len(), 4, "blank is no search");
}

#[test]
fn pages_are_cut_and_a_page_past_the_end_is_the_last() {
    let (accounts, made) = people();
    let small = |page: &str| {
        let mut view = View::parse(None, None, None, Some(page), None);
        view.size = 3;
        apply(&accounts, &made, &view)
    };
    let first = small("1");
    assert_eq!((names(&first).len(), first.pages), (3, 2));
    let second = small("2");
    assert_eq!(names(&second), ["Blake"]);
    assert_eq!(small("99").page, 2);
    assert_eq!(small("0").page, 1, "0 is not a page");
}

#[test]
fn nonsense_in_the_address_means_the_defaults() {
    let bad = View::parse(
        Some("a\u{7}b"),
        Some("password"),
        Some("sideways"),
        Some("x"),
        Some("7"),
    );
    assert_eq!(bad.search, "ab");
    assert_eq!((bad.sort, bad.page, bad.size), (None, 1, DEFAULT_SIZE));
    let long = "x".repeat(500);
    assert_eq!(
        View::parse(Some(&long), None, None, None, None)
            .search
            .len(),
        QUERY_LETTERS
    );
    assert_eq!(View::parse(None, None, None, None, Some("50")).size, 50);
}

#[test]
fn a_click_goes_up_then_down_then_back_and_links_keep_the_search() {
    let up = view(Some("name"), Some("up"));
    assert_eq!(
        view(None, None).next_sort(Key::Name),
        Some((Key::Name, true))
    );
    assert_eq!(up.next_sort(Key::Name), Some((Key::Name, false)));
    assert_eq!(view(Some("name"), Some("down")).next_sort(Key::Name), None);
    assert_eq!(up.next_sort(Key::Role), Some((Key::Role, true)));
    let mut with_search = up;
    with_search.search = "a&b c".into();
    assert_eq!(
        with_search.link("/admin/users", Some((Key::Role, false)), 2, 50),
        "/admin/users?q=a%26b%20c&sort=role&dir=down&page=2&per=50"
    );
    assert_eq!(
        view(None, None).link("/admin/users", None, 1, DEFAULT_SIZE),
        "/admin/users"
    );
}
