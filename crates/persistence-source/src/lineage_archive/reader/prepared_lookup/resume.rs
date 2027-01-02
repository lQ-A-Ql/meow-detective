use std::{rc::Rc, sync::atomic::AtomicBool, time::Instant};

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

    pub(in super::super) fn advance_scoped(
        &mut self,
        store: &SourceStore,
        verified: &VerifiedIndexCache,
        registrations: &[Registration],
        cancel: &AtomicBool,
        until: Option<Instant>,
    ) -> Result<bool> {
        check_cancel(cancel)?;
        let epoch = store.database().meta_mutation_epoch();
        if self.verified_meta_epoch != Some(epoch) {
            self.reset_for_epoch(epoch)?;
        }
        self.ensure_slots(store, verified, registrations, cancel, until)
    }

    fn extends(&self, registrations: &[Registration]) -> bool {
        if self
            .continuing
            .upgrade()
            .is_some_and(|saved| std::ptr::eq(saved.as_slice(), registrations))
        {
            return true;
        }
        registrations.starts_with(&self.active_prefix)
            && self.pending.as_ref().is_none_or(|pending| {
                registrations.get(self.active_prefix.len()) == Some(&pending.registration)
            })
    }

    pub(super) fn advance(
        &mut self,
        store: &SourceStore,
        verified: &VerifiedIndexCache,
        registrations: &[Registration],
        cancel: &AtomicBool,
        until: Option<Instant>,
    ) -> Result<bool> {
        check_cancel(cancel)?;
        let epoch = store.database().meta_mutation_epoch();
        if self.verified_meta_epoch == Some(epoch) {
            if self.active_prefix.starts_with(registrations)
                && registrations
                    .iter()
                    .all(|reg| self.has_verified_slot(&reg.seal))
            {
                return Ok(true);
            }
            if self.extends(registrations) {
                self.continuing = Default::default();
                self.replacement = None;
                return self.extend_prefix(store, verified, registrations, cancel, until);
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
        if !next.extend_prefix(store, verified, registrations, cancel, until)? {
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

    fn extend_prefix(
        &mut self,
        store: &SourceStore,
        verified: &VerifiedIndexCache,
        registrations: &[Registration],
        cancel: &AtomicBool,
        until: Option<Instant>,
    ) -> Result<bool> {
        let start = self.active_prefix.len();
        let done = self.ensure_slots(store, verified, &registrations[start..], cancel, until)?;
        if !done {
            return Ok(false);
        }
        self.active_prefix = registrations.to_vec();
        Ok(true)
    }
}
