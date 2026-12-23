//! A Skydive client. The wire format was learned from Joyride (MIT, see NOTICE), the code is our own.

pub mod login;
pub mod picture;
pub mod pointer;
pub mod session;

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn agent() -> &'static ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| ureq::Agent::config_builder()
        .http_status_as_error(false).max_redirects(0).https_only(true)
        .timeout_global(Some(std::time::Duration::from_secs(20)))
        .user_agent(concat!("Dashhands/", env!("CARGO_PKG_VERSION")))
        .build().into())
}
