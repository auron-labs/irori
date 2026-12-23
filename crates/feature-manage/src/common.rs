//! Small helpers shared by the management screens (re-exported from
//! [`irori_ui::manage_common`]).

pub(crate) use irori_ui::manage_common::*;

mod source_line;

pub use source_line::sign_in_again;
pub(crate) use source_line::store_source_line;
