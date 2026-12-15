//! The UI kernel every backend shares: section trees, panes, the keymap
//! trie, transients, the minibuffer and drawing. Never imports a backend.

pub mod command;
pub mod component;
pub mod confirm;
pub mod diff;
pub mod graph;
pub mod graph_image;
pub mod help;
pub mod input;
pub mod key_seq;
pub mod keymap;
pub mod pane;
pub mod pane_view;
pub mod prompt;
pub mod render;
pub mod search;
pub mod section;
pub mod sheet;
pub mod status_bar;
pub mod toast;
pub mod top_bar;
pub mod transient;
pub mod widen;
pub mod wrap;
