//! SSH core of d256 Shell (Stage 4): connection, host key check, authentication (password, keyboard-interactive,
//! private keys), keepalive and the error texts of the old version.

pub mod askpass;
mod connect;
pub mod context;
mod forward;
pub mod localport;
pub mod openssh;

pub use connect::*;
pub use d256_core::prompt::PromptKind;
pub use forward::{Forward, ForwardError, ForwardKind};
