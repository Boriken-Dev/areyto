//! The areyto server: the one place clients, sources and play targets meet.
//!
//! [`config`] reads the launch configuration, `areyto.cfg`; [`plugins`] maps provider libraries;
//! [`access`] says who a key or a password is and what rights they hold; [`node`] is a running node
//! and [`api`] its HTTP API.

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

pub mod access;
pub mod api;
pub mod config;
pub mod error;
pub mod forms;
pub mod node;
pub mod plugins;
pub mod tickets;
