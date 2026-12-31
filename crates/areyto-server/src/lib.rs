//! The areyto server: the one place clients, sources and play targets meet.
//!
//! [`config`] reads the launch configuration, `areyto.cfg`; [`plugins`] maps provider libraries;
//! [`access`] says who a key or a password is and what rights they hold, [`signins`] keeps their sign-ins; [`node`] is a
//! running node,
//! [`api`] its HTTP API, [`convert`] the films and sound converted as they are watched, [`tls`] its listener's certificate, [`caller`] who a request comes from and [`gate`] how
//! they may sign in, [`negotiate`] the formats it speaks and [`health`] the routes a supervisor asks; [`records`]
//! names providers' own tables as a person does; [`roles`]
//! says what one process of a catalog does and [`events`] shares events between the processes of a catalog whose database
//! announces them; [`worker`] is a node with no catalog, working for a server over that API.

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

pub mod access;
pub mod api;
pub mod caller;
pub mod config;
pub mod convert;
pub mod directory;
mod drawing;
pub mod error;
pub mod events;
pub mod forms;
pub mod gate;
pub mod health;
pub mod launch;
pub mod negotiate;
pub mod node;
mod output;
pub mod plugins;
mod receiver;
pub mod records;
pub mod roles;
pub mod schedule;
pub mod settings;
pub mod signins;
pub mod tickets;
pub mod tls;
pub mod worker;
