//! Legal model, cost profiles and route search.

pub mod legal;
pub mod profile;
pub mod route;
pub mod router;

pub use legal::{LegalRules, Ruling, Verdict};
pub use profile::Profile;
pub use route::Route;
pub use router::{CostTable, Legal, RouteError, Router, Snap};
