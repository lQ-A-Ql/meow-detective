use std::{path::Path, rc::Rc, sync::atomic::AtomicBool, time::Instant};

use super::{
    check_cancel, Error, PreparedIndex, Registration, Result, SourceStore, VerifiedIndexCache,
};

impl PreparedIndex {
    pub(in super::super) fn advance_window(
        &mut self,
        reader: &super::super::Reader,
        registrations: &Rc<Vec<Registration>>,
        cancel: &AtomicBool,
        until: Instant,
    ) -> Result<bool> {
        let result = self.advance(
            &reader.root,
            &reader.store,
            &reader.verified_indexes,
            registrations,
            cancel,
            Some(until),
        )?;
        if !result {
            let cursor = match &mut self.replacement {
                Some(next) => &mut next.continuing,
                None => &mut self.continuing,
            };
            *cursor = Rc::downgrade(registrations);
        }
        Ok(result)
    }

    fn extends(&self, registrations: &[Registration]) -> bool {
        // A Weak prevents in-place edits. Rc::make_mut detaches the old allocation.
        if self
            .continuing
            .upgrade()
            .is_some_and(|saved| std::ptr::eq(saved.as_slice(), registrations))
        {
            return true;
        }
        registrations.starts_with(&self.registrations)
            && self.pending.as_ref().is_none_or(|pending| {
                registrations.get(self.registrations.len()) == Some(&pending.registration)
            })
    }

    pub(super) fn advance(
        &mut self,
        root: &Path,
        store: &SourceStore,
        verified: &VerifiedIndexCache,
        registrations: &[Registration],
        cancel: &AtomicBool,
        until: Option<Instant>,
    ) -> Result<bool> {
        check_cancel(cancel)?;
        let epoch = store.database().meta_mutation_epoch();
        if self.verified_meta_epoch == Some(epoch) {
            if self.registrations.starts_with(registrations) {
                self.warned_live_fallback = false;
                return Ok(true);
            }
            if self.extends(registrations) {
                self.continuing = Default::default();
                self.replacement = None;
                return self.extend(root, store, verified, registrations, cancel, until);
            }
        }
        let mut next = self.replacement.take().unwrap_or_default();
        if next.verified_meta_epoch != Some(epoch) || !next.extends(registrations) {
            *next = Self {
                verified_meta_epoch: Some(epoch),
                ..Self::default()
            };
        }
        next.continuing = Default::default();
        if !next.extend(root, store, verified, registrations, cancel, until)? {
            self.replacement = Some(next);
            return Ok(false);
        }
        next.serial = self
            .serial
            .checked_add(1)
            .ok_or(Error::Limit("archive lookup history"))?;
        *self = *next;
        Ok(true)
    }
}
