//! What the windows of ShareX's Video and Audio editors share on Native Shell. An editor is plain state that implements
//! [`Editor`]; its window reads and changes it through a [`Handle`]. Around that are the [`controls`] of the panels, the
//! [`dialog`]s, the [`export`] with its progress, the [`transport`] under the preview and the [`timeline`]'s ruler, zoom
//! and sound levels.

pub mod controls;
pub mod dialog;
pub mod editor;
pub mod export;
pub mod timeline;
pub mod transport;
pub mod window;

use std::rc::Rc;

pub use editor::{Editor, Handle, Requests, Waker, describe_failure, thread, with_extension};

/// Something the app does for an editor.
pub type Callback<T, R = ()> = Rc<dyn Fn(T) -> R>;

/// A point of the window or a part of it, in pixels.
pub type Place = (f32, f32);
