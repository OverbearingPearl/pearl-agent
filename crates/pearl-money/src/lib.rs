//! pearl-money --- what a house says is left, and what a token bill is worth.
//!
//! Neither fact belongs to the queue. A balance is the vendor's answer about
//! an account or a key; a rate card is a dated snapshot of prices with the
//! conditions under which each rate applied. Both follow the house the
//! selected row is talking to, so they sit beside the provider adapter rather
//! than under `pearl-core`.
//!
//! No currency is converted, no two houses are summed. An estimate says
//! `est`; money the endpoint reported says `actual`. A house with no answer
//! stays silent instead of printing a zero.

pub mod balance;
pub mod price;
pub mod refresh;

pub use balance::{Balance, balance_url, parse, supports};
pub use price::{
    CATALOG_URL, Card, Override, Rate, estimate, estimate_nano, load_deepseek, load_openrouter,
    money, rate_at, symbol,
};
pub use refresh::{Snapshot, load_card, refresh_catalog};
