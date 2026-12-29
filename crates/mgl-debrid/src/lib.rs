//! Optional Maglev v1.8 service clients. Hosts own credentials, polling,
//! persistence and handing resolved links to a download queue.
pub mod debrid;
mod maglev_tls;
mod source;
pub use debrid::*;
