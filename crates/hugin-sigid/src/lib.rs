//! Telling what kind of signal something may be, from where it is and how
//! wide: a catalogue of known kinds of signal, as the Signal
//! Identification Guide (sigidwiki.com) lists them, and the matching of a
//! signal that was found against it.
//!
//! Only facts are kept of a kind of signal: its name, where and how wide
//! it is, how it is modulated, and where its page is. The wiki's texts,
//! pictures and recordings stay on the wiki, which a candidate links to.
//! Nothing of the catalogue comes with the program: it is fetched when
//! the user asks for it (`hugin-data`).

mod candidate;
mod catalog;
mod known_signal;

pub use candidate::Candidate;
pub use catalog::Catalog;
pub use known_signal::KnownSignal;
