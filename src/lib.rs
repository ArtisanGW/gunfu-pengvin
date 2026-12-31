//! Native PengVIn port of the Gun Fu Standalone resources and runtime.
//!
//! The original Windows ASI is data for analysis only; it is never loaded or
//! executed by this crate.

pub mod codec;
mod gunfu;
pub mod hud;
pub mod motion;
pub mod native;
pub mod resources;
pub mod time_scale;
pub mod transport;
mod validation;

pengvin_mod::declare_mod!(gunfu::GunFuMod);
