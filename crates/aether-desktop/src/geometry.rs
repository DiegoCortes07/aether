//! From the point a model named to the pixel of the desktop, and back to nothing else.
use crate::{Act, Grid, Point, Rect, Spot, View};

/// The size an image of `width` x `height` is sent at: never enlarged, same proportions, at least one pixel.
pub fn fit(width: u32, height: u32, max_width: u32, max_height: u32) -> (u32, u32) { let _ = (width, height, max_width, max_height); todo!() }

/// The physical pixel under `spot`. Refuses a point outside the image instead of moving it to the edge.
pub fn point(spot: Spot, grid: Grid, view: &View) -> Result<Point, String> { let _ = (spot, grid, view); todo!() }

/// The region between two corners given in any order, at least 16 pixels on each side and inside the view.
pub fn region(from: Spot, to: Spot, grid: Grid, view: &View) -> Result<Rect, String> { let _ = (from, to, grid, view); todo!() }

/// The same act with every point resolved.
pub fn act(act: &Act<Spot>, grid: Grid, view: &View) -> Result<Act<Point>, String> { let _ = (act, grid, view); todo!() }
