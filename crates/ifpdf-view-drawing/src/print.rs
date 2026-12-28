//! The plates as the print has them: a table of 256 per ink,
//! looked up per sample of a tile before the covering, so that an opaque ink covers by what it
//! prints and an ink lost on the press covers nothing. What a table holds is its maker's rule
//! (`ifpdf-view-qc`), not this file's.

use std::sync::Arc;

use crate::compose::ShownInks;
use crate::lines::Lines;
use crate::tiles::{Plate, Tile};

/// A printed sample for each of the plate's.
pub type Table = [u8; 256];

/// The plates as the print has them: an ink's name and its table, by name; an ink not named stays
/// as in the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Print {
    pub tables: Vec<(String, Arc<Table>)>,
}

impl Print {
    /// The table of the ink `name`.
    fn table(&self, name: &str) -> Option<&Table> {
        let found = self.tables.iter().find(|(ink, _)| ink == name);
        found.map(|(_, table)| &**table)
    }
}

/// `v` through `table`.
fn printed(table: &Table, v: u8) -> u8 {
    table.get(usize::from(v)).copied().unwrap_or(v)
}

/// The shown inks' plates of `tile`, each through its table, and the ground's values of its lines; `None` where no sample changes. The
/// tile itself stays as it is: the marks of a tool read the file's samples.
pub fn print(tile: &Tile, shown: &ShownInks, by: &Print) -> Option<Tile> {
    let is_shown = |plate: &&Plate| shown.inks.iter().any(|ink| ink.name == plate.name);
    let plates = || tile.plates.iter().filter(is_shown);
    let changes = plates().any(|plate| {
        by.table(&plate.name)
            .is_some_and(|table| plate.samples.iter().any(|v| printed(table, *v) != *v))
    });
    // The ground's value too, though no sample of the tile may be the ground's.
    let ground = |name: &str| {
        let value = tile.ground(name);
        by.table(name).map_or(value, |table| printed(table, value))
    };
    let changes = changes || plates().any(|plate| ground(&plate.name) != tile.ground(&plate.name));
    changes.then(|| Tile {
        key: tile.key,
        region: tile.region,
        plates: plates()
            .map(|plate| {
                plate.like(match by.table(&plate.name) {
                    Some(table) => {
                        let printed = plate.samples.iter().map(|v| printed(table, *v));
                        printed.collect::<Vec<u8>>().into()
                    }
                    None => plate.samples.clone(),
                })
            })
            .collect(),
        lines: tile.lines.as_ref().map(|lines| Lines {
            share: lines.share.clone(),
            ground: plates().map(|plate| ground(&plate.name)).collect(),
        }),
        ring: None,
        free: false,
    })
}
