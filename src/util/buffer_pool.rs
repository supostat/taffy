//! Buffers that the layout algorithms borrow for one run and give back.
//!
//! A container's layout algorithm needs scratch space for its items, its lines and the
//! out-of-flow boxes it positions, and it runs again whenever anything below the container
//! changes. Taking that space from a pool of the thread, and giving it back emptied, means that
//! laying a tree out again allocates nothing once every buffer has grown to the size it needs.
//!
//! A pool keeps every buffer given back to it: as many as were in use at once, each as large as
//! its largest use needed, for as long as the thread lives. Without `std` there are no
//! thread-local pools, and every buffer is allocated afresh.

use crate::util::sys::{Box, Vec};
use core::ops::{Deref, DerefMut};

/// A buffer that keeps its allocation when it is emptied.
pub(crate) trait Reusable: Default {
    /// Forgets the contents and keeps the allocation.
    fn empty(&mut self);
}

impl<T> Reusable for Vec<T> {
    fn empty(&mut self) {
        self.clear();
    }
}

impl<T: Reusable> Reusable for Box<T> {
    fn empty(&mut self) {
        T::empty(self);
    }
}

/// A buffer type with a pool of its own on every thread. [`pooled_buffers`] implements it.
pub(crate) trait Pooled: Reusable + 'static {
    /// The emptied buffers of this type the current thread gave back.
    #[cfg(feature = "std")]
    fn pool() -> &'static std::thread::LocalKey<core::cell::RefCell<Vec<Self>>>;
}

/// Gives every buffer type listed a pool of its own on every thread.
macro_rules! pooled_buffers {
    ($($buffer:ty),* $(,)?) => {
        $(
            impl $crate::util::buffer_pool::Pooled for $buffer {
                #[cfg(feature = "std")]
                fn pool() -> &'static std::thread::LocalKey<core::cell::RefCell<$crate::util::sys::Vec<Self>>> {
                    std::thread_local! {
                        static POOL: core::cell::RefCell<$crate::util::sys::Vec<$buffer>> =
                            const { core::cell::RefCell::new($crate::util::sys::Vec::new()) };
                    }
                    &POOL
                }
            }
        )*
    };
}
pub(crate) use pooled_buffers;

/// An empty buffer: one the current thread gave back before, or a new one.
pub(crate) fn take<B: Pooled>() -> B {
    #[cfg(feature = "std")]
    if let Ok(Some(buffer)) = B::pool().try_with(|pool| pool.borrow_mut().pop()) {
        return buffer;
    }
    B::default()
}

/// Empties the buffer and keeps it for the next [`take`] of the current thread. A thread that is
/// exiting, and a build without `std`, drop it instead.
pub(crate) fn give_back<B: Pooled>(buffer: B) {
    #[cfg(feature = "std")]
    {
        let mut buffer = buffer;
        buffer.empty();
        let _ = B::pool().try_with(move |pool| pool.borrow_mut().push(buffer));
    }
    #[cfg(not(feature = "std"))]
    drop(buffer);
}

/// A buffer taken from the pool of the current thread for as long as it lives: dropped, it goes
/// back emptied.
pub(crate) struct Scratch<B: Pooled>(B);

impl<B: Pooled> Scratch<B> {
    /// An empty buffer from the pool of the current thread.
    pub(crate) fn take() -> Self {
        Self(take())
    }
}

impl<B: Pooled> Deref for Scratch<B> {
    type Target = B;

    fn deref(&self) -> &B {
        &self.0
    }
}

impl<B: Pooled> DerefMut for Scratch<B> {
    fn deref_mut(&mut self) -> &mut B {
        &mut self.0
    }
}

impl<B: Pooled> Drop for Scratch<B> {
    fn drop(&mut self) {
        give_back(core::mem::take(&mut self.0));
    }
}
