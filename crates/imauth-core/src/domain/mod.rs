//! Pure domain types and logic. No I/O, no async, no Arc<>.

pub mod auth;
pub mod browser_fetch;
pub mod credential;
pub mod platform;
pub mod session;
pub mod set_cookie;

pub use credential::Credential;
pub use platform::{Platform, ProbeAnswer, ProbeVia, SessionCheck, SessionProbe, SessionVerdict};
pub use session::{Cookie, Session, SessionState};
