pub mod facades;
pub mod outlines;
pub mod prices;
pub mod records;

use crate::geo::geometry::Ring;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Kind {
    #[default]
    Home,
    Shop,
    Works,
    Worship,
    Monument,
    Shed,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Material {
    Brick,
    Stone,
    Concrete,
    Wood,
    Render,
}

#[derive(Clone, Default)]
pub struct Building {
    pub rings: Vec<Ring>,
    pub kind: Kind,
    pub floors: Option<f64>,
    pub height: Option<f64>,
    pub material: Option<Material>,
    pub nature: String,
    pub usage: String,
    pub built: Option<u32>,
}
