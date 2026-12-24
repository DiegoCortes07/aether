//! What needs no model: «baja», «vuelve atras», «abre spotify». Whole phrases only; anything else goes to the model.
use crate::{Act, Point};

/// The acts of a phrase understood completely, or `None`. `apps` tells whether an application of that name exists.
pub fn plan(phrase: &str, apps: &dyn Fn(&str) -> bool) -> Option<Vec<Act<Point>>> { let _ = (phrase, apps); todo!() }
