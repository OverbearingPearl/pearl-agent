//! shared --- one value behind one lock, cloned by handle.
//!
//! The surface and the runner hold the same queue, settings and gauge. This
//! wrapper is the one place that state is put behind an `Arc<Mutex<…>>`, and
//! the one place a poisoned lock is recovered instead of failing every later
//! caller. A clone points at the same value, as a handle should.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// A cheaply cloned handle to a value shared between threads.
pub struct Shared<T> {
    inner: Arc<Mutex<T>>,
}

impl<T> Shared<T> {
    /// Wrap a value for sharing.
    pub fn new(value: T) -> Self {
        Self {
            inner: Arc::new(Mutex::new(value)),
        }
    }

    /// The one lock. A panic that poisoned the value did it after this was
    /// called, so the state is still consistent: recover it rather than
    /// handing every later caller an error they cannot act on.
    pub fn lock(&self) -> MutexGuard<'_, T> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Read the value without exposing the guard.
    pub fn read<R>(&self, read: impl FnOnce(&T) -> R) -> R {
        read(&self.lock())
    }

    /// Change the value without exposing the guard.
    pub fn write<R>(&self, write: impl FnOnce(&mut T) -> R) -> R {
        write(&mut self.lock())
    }

    /// Run several steps under one lock.
    pub fn transaction<R>(&self, work: impl FnOnce(&mut T) -> R) -> R {
        self.write(work)
    }
}

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<T: Default> Default for Shared<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T: fmt::Debug> fmt::Debug for Shared<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Shared")
            .field("inner", &*self.lock())
            .finish()
    }
}
