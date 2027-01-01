//! Orders («encargos»): work that Aether takes to its end by itself, over the agents, the branches, the checks and the cloud
//! that the rest of it already knows how to handle. An order outlives the window that started it: the user may go on with
//! something else, close the program or turn the PC off.
//!
//! `model` is what an order is made of and what the user may do with it; `words` reads what they allowed from what they
//! typed; `start` is how one begins and `chat` the rest of what the user and the model say to them; `driver` moves it one
//! look at a time over a `World`, which a test can stop anywhere; `carry` and `worker` are the process that does that while
//! nobody looks; `says` is every text; `trees` is the Git of an order.
mod carry;
#[cfg(test)]
mod carry_tests;
pub(in crate::aether) mod chat;
pub(crate) mod checks;
mod logon;
pub(crate) mod worker;
mod crew;
mod driver;
#[cfg(test)]
mod driver_tests;
mod model;
#[cfg(test)]
mod real_tests;
mod says;
mod start;
mod stopped;
#[cfg(test)]
mod stopped_tests;
mod trees;
#[cfg(test)]
mod trees_tests;
mod words;
#[cfg(test)]
mod words_tests;
mod world;

pub(crate) use model::{Command, Order, State, Status, Step, Telling};
pub(in crate::aether) use words::asked;
#[cfg(test)]
pub(crate) use model::{Asks, Change, Grant, Hire, Job, Land, News, Place, Question, Reply};
