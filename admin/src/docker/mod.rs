// Docker control layer (Epic 4, ticket E4-05): the interface (trait) over the
// Docker API used to run commands, restart, inspect, read logs and health of the
// other containers, restricted to a fixed list of known commands.

// Part A: the interface, the service identification and the list of
// known commands.
#![allow(dead_code)]

pub mod error;
pub mod interface;
pub mod known_commands;
pub mod service;

// Part B (the real implementation) and Part C (the fake) will be
// added in later parts of the ticket.
