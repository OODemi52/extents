//! The document is the only authority for a sidecar destination and its expected revision.
//! GPU, filesystem and AppKit callbacks can interleave. A revision from one selection
//! must never be accepted for another, even after selecting the same path again.
use crate::core::{
    editing::EditRecipe,
    sidecar::{EditRevision, RetainedPhoto, Sidecar},
};
use anyhow::{ensure, Result};
use std::{path::Path, sync::Arc};

pub struct Document {
    pub path: String,
    pub token: u64,
    pub live: Sidecar,
    pub serial: u64,
    persisted: EditRecipe,
    source: Arc<RetainedPhoto>,
}

pub struct Write {
    token: u64,
    path: String,
    snapshot: Sidecar,
    source: Arc<RetainedPhoto>,
}

impl Document {
    pub fn open(path: String, token: u64) -> Result<Self> {
        let source = Arc::new(RetainedPhoto::open(&path)?);
        let live = source.read_edits()?;
        let persisted = live.recipe().clone();
        Ok(Self {
            path,
            token,
            live,
            serial: 0,
            persisted,
            source,
        })
    }

    pub fn owns(&self, token: u64) -> Result<()> {
        ensure!(
            token != 0 && token == self.token,
            "This selection has changed."
        );
        Ok(())
    }

    pub fn unchanged(&self) -> Result<()> {
        self.source.check()?;
        Ok(())
    }

    pub fn dirty(&self) -> bool {
        self.live.recipe() != &self.persisted
    }

    pub fn apply(&mut self, token: u64, serial: u64, recipe: EditRecipe) -> Result<()> {
        self.owns(token)?;
        ensure!(serial > self.serial, "An updated edit has already arrived.");
        // Allow an existing recipe outside the interactive EV range to round-trip.
        ensure!(
            recipe.exposure_ev.abs() <= 5.0
                || recipe.exposure_ev == self.live.recipe().exposure_ev
                || recipe.exposure_ev == self.persisted.exposure_ev,
            "Exposure is outside the slider range."
        );
        self.live.set_recipe(recipe)?;
        self.serial = serial;
        Ok(())
    }

    /// Serialize saves on the I/O queue. Never take the document lock over a write.
    pub fn pending(&self, token: u64, serial: u64) -> Result<Option<Write>> {
        self.owns(token)?;
        ensure!(self.serial == serial, "The requested edit is not current.");
        Ok(self.dirty().then(|| Write {
            token,
            path: self.path.clone(),
            snapshot: self.live.clone(),
            source: Arc::clone(&self.source),
        }))
    }

    pub fn complete(&mut self, write: Write, revision: EditRevision) -> Result<()> {
        self.owns(write.token)?;
        ensure!(
            Arc::ptr_eq(&self.source, &write.source) && self.path == write.path,
            "This selection has changed."
        );
        ensure!(
            self.live.revision() == write.snapshot.revision()
                && self
                    .live
                    .revision()
                    .is_some_and(|base| base.source == revision.source)
                && revision.document.is_some(),
            "Another save finished first."
        );
        self.persisted = write.snapshot.recipe().clone();
        self.live.accept_revision(revision);
        Ok(())
    }
}

impl Write {
    pub fn commit(&self) -> Result<EditRevision> {
        // The shared writer compares bytes. A different inode with identical bytes
        // or a redirected parent directory must not inherit the pending save.
        self.source.check()?;
        let path = Path::new(&self.path);
        ensure!(
            path.canonicalize()? == path,
            "The photo path changed. Reopen it before saving."
        );
        Ok(self.source.save_edits(&self.snapshot)?)
    }
}

#[cfg(test)]
mod tests;
