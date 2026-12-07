//! Environment settings. The product was renamed from SampleVault to R9 CLOUD:
//! every setting reads `R9_<NAME>` first and falls back to `SAMPLEVAULT_<NAME>`,
//! so servers and machines configured before the rename keep working.

use std::env::VarError;
use std::ffi::OsString;

pub fn var(name: &str) -> Result<String, VarError> {
    std::env::var(format!("R9_{name}")).or_else(|_| std::env::var(format!("SAMPLEVAULT_{name}")))
}

pub fn var_os(name: &str) -> Option<OsString> {
    std::env::var_os(format!("R9_{name}")).or_else(|| std::env::var_os(format!("SAMPLEVAULT_{name}")))
}

/// The value, or an empty string when neither name is set.
pub fn get(name: &str) -> String {
    var(name).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_new_name_wins_and_the_old_one_still_works() {
        std::env::set_var("SAMPLEVAULT_ENV_RENAME_PROBE", "old");
        assert_eq!(get("ENV_RENAME_PROBE"), "old");
        std::env::set_var("R9_ENV_RENAME_PROBE", "new");
        assert_eq!(get("ENV_RENAME_PROBE"), "new");
        assert!(var_os("ENV_RENAME_PROBE_MISSING").is_none());
        assert_eq!(get("ENV_RENAME_PROBE_MISSING"), "");
    }
}
