//! PlayStation Remote Play (work in progress on the `psn` branch; not used by the app yet).
//! Everything Xbox lives elsewhere and doesn't depend on this module.

pub mod discovery;

/// Reading what people type for the PlayStation plugin (account ID, console address). Used
/// by the app; it involves no console and no network.
pub mod account;
