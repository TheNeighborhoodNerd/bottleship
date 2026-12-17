//! Reading what a visitor typed into a form.
//!
//! Browsers send form answers as `name=value&other=value`, with spaces as `+`
//! and other special characters as `%` codes. The decoding is the
//! `form_urlencoded` package's (the one the `url` package uses); it never
//! fails: anything malformed is kept as typed, or dropped past the limits.

/// More answers than this in one form are ignored. Bottleship's forms are short.
pub const MAX_FIELDS: usize = 64;
/// The most answers kept from a long form: the import's list, which sends one
/// per ticked box, and Page access, which sends a few per row (see
/// [`FormAnswers::parse_list`]). More than fits in the bytes a form may have,
/// so a list that is too long is refused in words, never cut off unseen.
pub const MAX_LIST_FIELDS: usize = 2_000;
const _: () = assert!(MAX_LIST_FIELDS > crate::homepage::MAX_SERVICES + 8);

/// The answers from one form, in the order the browser sent them.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FormAnswers {
    pairs: Vec<(String, String)>,
}

impl FormAnswers {
    /// Decodes `name=value&...` (a web address's query, or a form's body).
    pub fn parse(encoded: &str) -> Self {
        Self::parse_up_to(encoded, MAX_FIELDS)
    }

    /// [`FormAnswers::parse`] for a list of boxes to tick: up to
    /// [`MAX_LIST_FIELDS`] answers.
    pub fn parse_list(encoded: &str) -> Self {
        Self::parse_up_to(encoded, MAX_LIST_FIELDS)
    }

    fn parse_up_to(encoded: &str, most: usize) -> Self {
        let pairs = form_urlencoded::parse(encoded.as_bytes())
            .take(most)
            .map(|(name, value)| (name.into_owned(), value.into_owned()))
            .collect();
        Self { pairs }
    }

    /// The first answer called `name`, if there is one.
    ///
    /// Only the first counts, so a second copy added to the address can't
    /// quietly replace what the form sent.
    pub fn get(&self, name: &str) -> Option<&str> {
        self.pairs
            .iter()
            .find(|(field, _)| field == name)
            .map(|(_, value)| value.as_str())
    }
}

impl FormAnswers {
    /// Answers already split into names and values (from a form that sent a
    /// file, which arrives in a different layout). Past [`MAX_FIELDS`] are
    /// dropped, as with [`FormAnswers::parse`].
    pub fn from_pairs(pairs: Vec<(String, String)>) -> Self {
        Self {
            pairs: pairs.into_iter().take(MAX_FIELDS).collect(),
        }
    }

    /// Every answer, in order, as sent. For a confirm step that sends the
    /// same form again.
    pub fn pairs(&self) -> impl Iterator<Item = (&str, &str)> {
        self.pairs
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
    }

    /// Every answer called `name`, in order. For a list of checkboxes, which
    /// sends one copy of its name per ticked box.
    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.pairs
            .iter()
            .filter(move |(field, _)| field == name)
            .map(|(_, value)| value.as_str())
    }
}

/// What [`percent_encode`] turns into a `%` code: everything but letters,
/// digits, `/` and `-_.~`.
const ENCODED: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~')
    .remove(b'/');

/// Encodes text for carrying inside a web address's `?name=value` (the
/// opposite of what [`FormAnswers::parse`] does). Letters, digits, `/` and
/// `-_.~` are kept; everything else becomes a `%` code.
pub fn percent_encode(text: &str) -> String {
    percent_encoding::utf8_percent_encode(text, ENCODED).to_string()
}

/// [`percent_encode`], with `/` encoded too: for a value that stands between
/// slashes, or that another program reads. Only letters, digits and `-_.~`
/// are kept.
pub fn encode_value(text: &str) -> String {
    const ALL_ENCODED: &percent_encoding::AsciiSet = &ENCODED.add(b'/');
    percent_encoding::utf8_percent_encode(text, ALL_ENCODED).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_what_browsers_send() {
        let answers = FormAnswers::parse("site_name=My+site%21&empty=&flag");
        assert_eq!(answers.get("site_name"), Some("My site!"));
        assert_eq!(answers.get("empty"), Some(""));
        assert_eq!(answers.get("flag"), Some(""));
        assert_eq!(answers.get("missing"), None);
    }

    #[test]
    fn encodes_a_slash_only_where_asked() {
        assert_eq!(percent_encode("a/b c-_.~é"), "a/b%20c-_.~%C3%A9");
        assert_eq!(encode_value("a/b c-_.~é"), "a%2Fb%20c-_.~%C3%A9");
    }

    #[test]
    fn decodes_letters_from_any_language() {
        let answers = FormAnswers::parse("name=%C3%A9t%C3%A9%20%D8%B3%D9%84%D8%A7%D9%85");
        assert_eq!(answers.get("name"), Some("été سلام"));
    }

    #[test]
    fn broken_codes_are_kept_as_typed() {
        let answers = FormAnswers::parse("a=100%&b=%zz&c=%4");
        assert_eq!(answers.get("a"), Some("100%"));
        assert_eq!(answers.get("b"), Some("%zz"));
        assert_eq!(answers.get("c"), Some("%4"));
    }

    #[test]
    fn broken_text_does_not_fail() {
        let answers = FormAnswers::parse("a=%FF%FE");
        assert_eq!(answers.get("a"), Some("\u{FFFD}\u{FFFD}"));
    }

    #[test]
    fn text_is_encoded_for_an_address() {
        assert_eq!(percent_encode("/a b/é?x=1&y"), "/a%20b/%C3%A9%3Fx%3D1%26y");
        assert_eq!(percent_encode("Az09-_.~"), "Az09-_.~");
    }

    #[test]
    fn the_first_copy_of_a_name_wins() {
        let answers = FormAnswers::parse("role=member&role=admin");
        assert_eq!(answers.get("role"), Some("member"));
    }

    #[test]
    fn very_long_forms_are_cut_off() {
        let encoded: Vec<String> = (0..MAX_FIELDS + 10).map(|n| format!("f{n}=x")).collect();
        let answers = FormAnswers::parse(&encoded.join("&"));
        assert_eq!(answers.get(&format!("f{}", MAX_FIELDS - 1)), Some("x"));
        assert_eq!(answers.get(&format!("f{MAX_FIELDS}")), None);
        // A list of boxes keeps more, and is still cut off.
        let encoded: Vec<String> = (0..MAX_LIST_FIELDS + 10)
            .map(|n| format!("f{n}=x"))
            .collect();
        let answers = FormAnswers::parse_list(&encoded.join("&"));
        let last = format!("f{}", MAX_LIST_FIELDS - 1);
        assert_eq!(answers.get(&last), Some("x"));
        assert_eq!(answers.get(&format!("f{MAX_LIST_FIELDS}")), None);
    }
}
