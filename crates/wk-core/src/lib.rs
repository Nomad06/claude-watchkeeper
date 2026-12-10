pub mod agents;
pub mod api;
pub mod client;
pub mod config;
pub mod copy;
pub mod doctor;
pub mod events;
pub mod fmt;
pub mod footer;
pub mod hook;
mod jq;
pub mod jump;
pub mod ledger;
pub mod localtime;
pub mod logbook;
pub mod notify;
pub mod paths;
pub mod problems;
pub mod proc;
pub mod quiet;
pub mod rules;
pub mod schedule;
pub mod sessions;
pub mod settings;
pub mod signals;
pub mod slack_app;
pub mod steps;
pub mod style;
pub mod terminal;
#[cfg(test)]
mod testutil;
pub mod transcript;
pub mod usage;

/// Seconds since the epoch: `WATCHKEEPER_NOW` when set (digits only), else the clock.
pub fn now() -> i64 {
    now_from(&|k| std::env::var(k).ok())
}

pub fn now_from(env: &dyn Fn(&str) -> Option<String>) -> i64 {
    if let Some(v) = env("WATCHKEEPER_NOW") {
        if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(n) = v.parse() {
                return n;
            }
        }
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn now_reads_digits_only() {
        let with = |v: Option<&'static str>| now_from(&move |_| v.map(String::from));
        assert_eq!(with(Some("1764847920")), 1764847920);
        let sys = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        for v in [Some(""), Some("-5"), Some("12x"), None] {
            assert!((with(v) - sys).abs() <= 5, "{v:?}");
        }
    }

    #[test]
    fn now_uses_process_env_without_override() {
        // WATCHKEEPER_NOW is not set by the test runner.
        if std::env::var_os("WATCHKEEPER_NOW").is_none() {
            let sys = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs() as i64;
            assert!((now() - sys).abs() <= 5);
        }
    }
}
