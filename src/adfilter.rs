use once_cell::sync::OnceCell;
use std::sync::Mutex;

static BLOCK: OnceCell<Mutex<Vec<String>>> = OnceCell::new();

fn block() -> &'static Mutex<Vec<String>> {
    BLOCK.get_or_init(|| Mutex::new(vec!["广告".into(), "预告".into()]))
}

pub fn set(classes: Vec<String>) {
    *block().lock().unwrap() = classes;
}

pub fn blocked(type_name: &str) -> bool {
    matches_rules(type_name, &block().lock().unwrap())
}

fn matches_rules(type_name: &str, rules: &[String]) -> bool {
    if type_name.is_empty() {
        return false;
    }
    rules
        .iter()
        .map(|k| k.trim())
        .any(|k| !k.is_empty() && type_name.contains(k))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audit_rules_only_match_nonempty_keywords_in_category() {
        let rules = vec![" 电影预告 ".to_owned(), "".to_owned(), "   ".to_owned()];
        assert!(!matches_rules("动作片", &rules));
        assert!(!matches_rules("电影", &rules[..1]));
        assert!(matches_rules("最新电影预告片", &rules));
        assert!(!matches_rules("", &rules));
    }
}
