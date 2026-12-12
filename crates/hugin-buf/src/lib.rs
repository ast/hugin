//! Pre-allocated buffers for the sample paths.
//!
//! `SharedBufferPool` is what the engine uses between threads: a producer
//! fills a pooled buffer once, freezes it, and every consumer shares it by
//! reference count. `Doublemap` is a double-mapped (mirrored) buffer kept for
//! stages that need contiguous views of a ring; nothing uses it yet.

mod doublemap;
mod shared_buffer_pool;

pub use doublemap::{Doublemap, DoublemapError};
pub use shared_buffer_pool::{BufferMut, Shared, SharedBufferPool};
