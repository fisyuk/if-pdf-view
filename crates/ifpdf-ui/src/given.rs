//! What a widget hands back without looking into it: a row of a menu is made with what it runs, and a
//! pick gives that to who made the row.

use std::any::Any;
use std::fmt::{self, Debug};
use std::sync::Arc;

/// A value of the program above, whatever its type. Two are equal when their values are, and never
/// when their types differ.
#[derive(Clone)]
pub struct Given(Arc<dyn Value>);

trait Value: Debug + Send + Sync {
    fn any(&self) -> &dyn Any;
    fn same(&self, other: &dyn Any) -> bool;
}

impl<T: Debug + PartialEq + Send + Sync + 'static> Value for T {
    fn any(&self) -> &dyn Any {
        self
    }

    fn same(&self, other: &dyn Any) -> bool {
        other.downcast_ref::<T>() == Some(self)
    }
}

impl Given {
    pub fn new(value: impl Debug + PartialEq + Send + Sync + 'static) -> Given {
        Given(Arc::new(value))
    }

    /// The value, where it is of this type.
    pub fn of<T: 'static>(&self) -> Option<&T> {
        (*self.0).any().downcast_ref()
    }
}

impl PartialEq for Given {
    fn eq(&self, other: &Given) -> bool {
        (*self.0).same((*other.0).any())
    }
}

impl Debug for Given {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        (*self.0).fmt(f)
    }
}

#[cfg(test)]
mod tests {
    use super::Given;

    /// Equal by what they hold, not by where it lies: a list made again of the same rows is no other
    /// list, and one that is open stays so.
    #[test]
    fn two_are_equal_by_their_values() {
        let name = |name: &str| Given::new(name.to_string());
        assert_eq!(name("fit"), name("fit"));
        assert_ne!(name("fit"), name("whole"));
        assert_ne!(Given::new(1_u32), Given::new(1_u64));
        assert_eq!(Given::new(1_u32).of::<u32>(), Some(&1));
        assert_eq!(Given::new(1_u32).of::<u64>(), None);
    }
}
