//! Every name the linker has met, once, numbered. The empty one is `EMPTY`.

use crate::{EMPTY, Id};
use grasp_ir::Names;
use grasp_ir::pack::Numbering;
use std::ops::{Deref, DerefMut};

pub(crate) struct Strings(Names);

impl Default for Strings {
    fn default() -> Self {
        let mut names = Names::default();
        let empty = names.get("");
        debug_assert_eq!(empty, EMPTY);
        Strings(names)
    }
}

impl Deref for Strings {
    type Target = Names;

    fn deref(&self) -> &Names {
        &self.0
    }
}

impl DerefMut for Strings {
    fn deref_mut(&mut self) -> &mut Names {
        &mut self.0
    }
}

impl Numbering for Strings {
    fn number(&mut self, name: &str) -> Id {
        self.0.get(name)
    }
}
