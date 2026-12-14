//! Fetches what Hugin knows from elsewhere, and keeps it in the cache
//! directory: so far the EiBi schedules of shortwave broadcasts.
//!
//! Nothing here runs by itself: a program decides when to fetch. The
//! engine never does. A fetch says only what an HTTP request must; no
//! word of the user or their receiver goes out.

mod eibi_cache;

pub use eibi_cache::{EibiCache, Fetched};
