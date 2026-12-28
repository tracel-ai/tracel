/// Whether the server stores what is logged under this label. It says so only in its own log.
pub fn is_stored(key: &str, value: &str) -> bool {
    let is_key_valid = (1..=64).contains(&key.len())
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte));
    let is_value_valid =
        (1..=256).contains(&value.chars().count()) && !value.chars().any(char::is_control);
    is_key_valid && is_value_valid
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::a_word("split", "valid")]
    #[case::every_kind_of_key_character("Data-set_v1.2", "a")]
    #[case::a_value_with_spaces("set", "held out")]
    fn a_label_within_the_rules_is_stored(#[case] key: &str, #[case] value: &str) {
        assert!(is_stored(key, value));
    }

    #[rstest]
    #[case::no_key("", "valid")]
    #[case::a_key_with_a_space("data set", "valid")]
    #[case::a_key_too_long(&"k".repeat(65), "valid")]
    #[case::no_value("split", "")]
    #[case::a_value_of_two_lines("split", "a\nb")]
    #[case::a_value_too_long("split", &"v".repeat(257))]
    fn a_label_outside_the_rules_is_not_stored(#[case] key: &str, #[case] value: &str) {
        assert!(!is_stored(key, value));
    }
}
