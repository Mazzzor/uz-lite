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
    if type_name.is_empty() {
        return false;
    }
    block()
        .lock()
        .unwrap()
        .iter()
        .any(|k| type_name.contains(k) || k.contains(type_name))
}
