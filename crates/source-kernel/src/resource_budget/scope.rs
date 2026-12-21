use std::{cell::RefCell, marker::PhantomData, rc::Rc, sync::Arc};

use super::ResourcePool;

#[derive(Clone)]
struct ActivePool {
    root: ResourcePool,
    pool: ResourcePool,
}

thread_local! {
    static ACTIVE_POOL: RefCell<Option<ActivePool>> = const { RefCell::new(None) };
}

/// Resource permits retain their pools after this thread's routing scope ends.
#[must_use]
pub struct ResourceScope {
    previous: Option<ActivePool>,
    _thread: PhantomData<Rc<()>>,
}

impl ResourcePool {
    pub(crate) fn root_pool(&self) -> Self {
        let mut root = self.clone();
        loop {
            let parent = root.0.parent.as_ref().map(|parent| {
                parent
                    .lock()
                    .expect("resource parent lock poisoned")
                    .pool
                    .clone()
            });
            match parent {
                Some(parent) => root = parent,
                None => return root,
            }
        }
    }

    pub fn enter(&self) -> ResourceScope {
        let previous = ACTIVE_POOL.replace(Some(ActivePool {
            root: self.root_pool(),
            pool: self.clone(),
        }));
        ResourceScope {
            previous,
            _thread: PhantomData,
        }
    }

    pub(crate) fn routed(&self) -> Option<Self> {
        ACTIVE_POOL.with(|active| {
            active
                .borrow()
                .as_ref()
                .filter(|active| {
                    Arc::ptr_eq(&self.0, &active.root.0) && !Arc::ptr_eq(&self.0, &active.pool.0)
                })
                .map(|active| active.pool.clone())
        })
    }

    pub(crate) fn scoped_consumer(&self) -> Option<Self> {
        ACTIVE_POOL.with(|active| {
            active
                .borrow()
                .as_ref()
                .filter(|active| Arc::ptr_eq(&self.0, &active.root.0))
                .map(|active| active.pool.clone())
        })
    }
}

pub fn current_pool() -> ResourcePool {
    ACTIVE_POOL
        .with(|active| active.borrow().as_ref().map(|active| active.pool.clone()))
        .unwrap_or_else(|| super::global_pool().clone())
}

impl Drop for ResourceScope {
    fn drop(&mut self) {
        ACTIVE_POOL.set(self.previous.take());
    }
}
