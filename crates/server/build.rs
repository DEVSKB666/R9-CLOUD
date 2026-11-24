fn main() {
    // Version shown in the Owner console and /v1/admin/system. CI sets R9_GIT_SHA;
    // local builds fall back to `git rev-parse`.
    let sha = std::env::var("R9_GIT_SHA").ok().filter(|v| !v.is_empty()).or_else(|| {
        std::process::Command::new("git").args(["rev-parse", "--short", "HEAD"]).output().ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
    }).unwrap_or_else(|| "dev".into());
    println!("cargo:rustc-env=R9_GIT_SHA={sha}");
    println!("cargo:rerun-if-env-changed=R9_GIT_SHA");
}
