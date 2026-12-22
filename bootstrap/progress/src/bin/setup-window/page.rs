//! Which page the window shows: main's, which root put beside the package, or
//! the one built into this program.

/// Made for the messages of the reader in the same package.
const BUILT_IN: &str = include_str!("page.html");

/// Main moves on while this program stays, so its page must be whole and made
/// for the same messages.
pub fn choose(main: Option<String>) -> String {
    main.filter(|page| {
        page.trim_end().ends_with("</html>")
            && version(page).is_some_and(|v| version(BUILT_IN) == Some(v))
    })
    .unwrap_or_else(|| BUILT_IN.into())
}

fn version(page: &str) -> Option<&str> {
    let (_, rest) = page.split_once(r#"<meta name="setup-view" content=""#)?;
    Some(rest.split_once('"')?.0)
}

#[cfg(test)]
mod tests {
    use super::{choose, BUILT_IN};

    #[test]
    fn only_a_whole_page_for_the_same_messages_replaces_the_built_in_one() {
        let main = BUILT_IN.replace("Setting up", "Preparing");
        assert_ne!(main, BUILT_IN);
        assert_eq!(choose(Some(main.clone())), main);

        let newer = main.replace(r#"content="1""#, r#"content="2""#);
        assert_ne!(newer, main);
        let cut = main[..main.len() / 2].to_owned();
        let other = "<html>Sign in to continue</html>".to_owned();
        for page in [Some(newer), Some(cut), Some(other), None] {
            assert_eq!(choose(page), BUILT_IN);
        }
    }
}
