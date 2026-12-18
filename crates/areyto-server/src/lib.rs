//! The areyto server: the one place clients, sources and play targets meet.
//!
//! [`config`] reads the launch configuration, `areyto.cfg`; [`plugins`] maps provider libraries;
//! [`access`] says who a key or a password is and what rights they hold; [`node`] is a running node,
//! [`api`] its HTTP API and [`health`] the routes a supervisor asks; [`worker`] is a node with no catalog, working
//! for a server over that API.

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

pub mod access;
pub mod api;
pub mod config;
pub mod error;
pub mod forms;
pub mod health;
pub mod node;
pub mod plugins;
pub mod tickets;
pub mod worker;
