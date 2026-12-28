use std::collections::BTreeSet;
use std::sync::Mutex;

/// Prints a warning the first time only; commands may build the plan several times.
pub(crate) fn warn_once(message: &str) {
    static SEEN: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    if SEEN
        .lock()
        .map_or(true, |mut seen| seen.insert(message.to_owned()))
    {
        eprintln!("warning: {message}");
    }
}
