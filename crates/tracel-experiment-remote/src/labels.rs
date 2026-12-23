//! The labels the server refuses, which it says only in its own log.

use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;

/// Warns, once for each label, that the server stores none of the values logged under it.
#[derive(Default)]
pub struct RefusedLabels {
    warned: Mutex<HashSet<(String, String)>>,
}

impl RefusedLabels {
    /// Warns of those of `labels` the server refuses, unless it did already.
    pub fn warn(&self, labels: &BTreeMap<String, String>) {
        for (key, value) in self.new_among(labels) {
            tracing::warn!(
                key,
                value,
                "The server stores none of the metrics logged under this label"
            );
        }
    }

    /// Those of `labels` the server refuses that no earlier call returned.
    ///
    /// The warnings are logged once the lock is released, since they can be recorded by the very
    /// session that warns.
    fn new_among<'a>(&self, labels: &'a BTreeMap<String, String>) -> Vec<(&'a str, &'a str)> {
        let mut warned = self.warned.lock().unwrap();
        labels
            .iter()
            .filter(|(key, value)| !is_stored(key, value))
            .filter(|(key, value)| warned.insert((key.to_string(), value.to_string())))
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect()
    }
}

fn is_stored(key: &str, value: &str) -> bool {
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

    fn label(key: &str, value: &str) -> BTreeMap<String, String> {
        BTreeMap::from([(key.to_string(), value.to_string())])
    }

    #[rstest]
    #[case::a_word("split", "valid")]
    #[case::every_kind_of_key_character("Data-set_v1.2", "a")]
    #[case::a_value_with_spaces("set", "held out")]
    fn a_label_the_server_stores_is_not_refused(#[case] key: &str, #[case] value: &str) {
        assert_eq!(RefusedLabels::default().new_among(&label(key, value)), []);
    }

    #[rstest]
    #[case::no_key("", "valid")]
    #[case::a_key_with_a_space("data set", "valid")]
    #[case::a_key_too_long(&"k".repeat(65), "valid")]
    #[case::no_value("split", "")]
    #[case::a_value_of_two_lines("split", "a\nb")]
    #[case::a_value_too_long("split", &"v".repeat(257))]
    fn a_label_the_server_does_not_store_is_refused(#[case] key: &str, #[case] value: &str) {
        assert_eq!(
            RefusedLabels::default().new_among(&label(key, value)),
            [(key, value)]
        );
    }

    #[test]
    fn a_refused_label_is_reported_once() {
        let refused = RefusedLabels::default();
        refused.new_among(&label("data set", "a"));

        assert_eq!(refused.new_among(&label("data set", "a")), []);
    }
}
