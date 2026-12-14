//! Parts of the application that are not media types, and what media types tell them.
//!
//! A media type is a [`crate::media::MediaModule`]. Everything else that wants tables of its
//! own and a place among the core's services (the metadata gateway is the first) is an
//! [`Extension`]: the core applies its migrations after those of the media types and attaches
//! it once its own services exist. What an extension offers to the rest of the process it
//! puts into the core with [`crate::Core::provide`], under its type.
//!
//! An extension must not know the media types by name. A media type says what it needs from
//! an extension by putting a value of a type the extension defines into its
//! [`Declarations`]; the extension reads those values from the registry and works from them
//! alone. A media type that declares nothing gets nothing.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::Arc;

use mediarr_db::sea_orm_migration::MigrationTrait;

/// A part of the application that is attached to the core when it opens.
#[async_trait::async_trait]
pub trait Extension: Send + Sync + 'static {
    /// The name the extension is known by in messages.
    fn name(&self) -> &'static str;

    /// Schema owned by the extension, applied after that of the media types.
    fn migrations(&self) -> Vec<Box<dyn MigrationTrait>> {
        Vec::new()
    }

    /// Builds the extension's services from the core's and registers what it runs: commands,
    /// health checks, housekeeping. It takes from the core the services it needs and must not
    /// keep the core itself, which owns what is provided to it.
    async fn attach(&self, core: &crate::Core) -> crate::Result<()>;
}

/// Values kept by their type: one value of each type at most.
#[derive(Clone, Default)]
pub struct Declarations {
    values: HashMap<TypeId, Arc<dyn Any + Send + Sync>>,
}

impl std::fmt::Debug for Declarations {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Declarations").field("count", &self.values.len()).finish()
    }
}

impl Declarations {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `value`, replacing a value of the same type.
    pub fn with<T: Any + Send + Sync>(mut self, value: T) -> Self {
        self.insert(Arc::new(value));
        self
    }

    pub(crate) fn insert<T: Any + Send + Sync>(&mut self, value: Arc<T>) {
        self.values.insert(TypeId::of::<T>(), value);
    }

    /// The value of type `T`, when there is one.
    pub fn get<T: Any + Send + Sync>(&self) -> Option<Arc<T>> {
        self.values.get(&TypeId::of::<T>()).cloned().and_then(|value| value.downcast::<T>().ok())
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq)]
    struct Wanted(&'static str);
    #[derive(Debug, PartialEq)]
    struct Other(u32);

    #[test]
    fn a_declaration_is_found_by_its_type_and_only_by_its_type() {
        let empty = Declarations::new();
        assert!(empty.is_empty());
        assert_eq!(empty.get::<Wanted>(), None);

        let declared = Declarations::new().with(Wanted("posters")).with(Other(7));
        assert_eq!(declared.get::<Wanted>().as_deref(), Some(&Wanted("posters")));
        assert_eq!(declared.get::<Other>().as_deref(), Some(&Other(7)));
        assert_eq!(declared.get::<String>(), None);
        // A second value of a type takes the place of the first.
        let replaced = declared.with(Wanted("fanart"));
        assert_eq!(replaced.get::<Wanted>().as_deref(), Some(&Wanted("fanart")));
        assert_eq!(replaced.get::<Other>().as_deref(), Some(&Other(7)));
    }
}
