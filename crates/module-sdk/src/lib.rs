//! `module-sdk`: the guest crate for content modules (01 §2.8, requirement
//! M4).
//!
//! A content module is a Rust `cdylib` built for `wasm32-unknown-unknown`
//! and wrapped as a component of the WIT world
//! `site:module/content-module@0.1.0` (01 §4.1). This crate gives it:
//!
//! - [`prelude`]: the WIT types ([`Instance`](prelude::Instance),
//!   [`Output`](prelude::Output), [`Page`](prelude::Page), …), the
//!   [`Renderer`] trait and the [`export_module!`] macro;
//! - the [`Renderer`] trait, one static function per `renderer` export
//!   (`describe`, `validate`, `render`), and [`export_module!`], which emits
//!   the export glue;
//! - host-call wrappers that mirror the WIT imports: [`content`], [`site`],
//!   [`assets`], [`transclusion`], [`diagnostics`] and [`parent`]. A module
//!   may call only the interfaces its manifest lists in
//!   `capabilities.imports` (01 §4.2);
//! - typed fields: [`Instance::fields`](prelude::Instance::fields) reads the
//!   header as any `serde` type, and
//!   [`Instance::section`](prelude::Instance::section) gives a part's source.
//!
//! ```ignore
//! use module_sdk::{prelude::*, content, parent};
//!
//! struct Recipe;
//! impl Renderer for Recipe {
//!     fn describe() -> Json {
//!         include_str!("../schema.json").into()
//!     }
//!     fn render(inst: Instance) -> Result<Output, Vec<Diagnostic>> {
//!         let f: RecipeFields = inst.fields()?;
//!         let mut out = parent::render(&inst)?;                 // delegate (M6)
//!         let page = out.page.get_or_insert_with(Page::default);
//!         page.main += &content::markdown(&f.method, Profile::Block, None)?;
//!         Ok(out)
//!     }
//! }
//! export_module!(Recipe);
//! ```
//!
//! # Testing: `MockHost` is not the authoritative test
//!
//! On `wasm32` the wrappers call the host. On native targets they call the
//! [`MockHost`] installed on the current thread, so `cargo test` can run a
//! module's [`Renderer`] natively for fast feedback. The mock is only as
//! right as its canned answers: it runs no render-core, no limits and no
//! capability checks. **`module test`, which runs the built component in
//! wasmtime against the real `render-core.wasm` with the manifest's budget,
//! is the authoritative test** (01 §2.8). With no `MockHost` installed,
//! native wrappers never panic: they return an error carrying an
//! [`E-MOCK-HOST`](codes::E_MOCK_HOST) diagnostic, or an empty result where
//! the WIT function has no error channel.
//!
//! # `unsafe`
//!
//! This crate has no hand-written `unsafe`. Its lint table sets
//! `unsafe_code = "deny"` rather than the workspace's `forbid` for two
//! generated places only: the [`bindings`] module, which holds
//! wit-bindgen's output, and the module [`export_module!`] emits in the
//! module crate around wit-bindgen's export glue. A module crate copies the
//! same lint table and allows nothing itself.

mod host;
#[cfg(not(target_arch = "wasm32"))]
mod mock;
mod types;

pub use host::{assets, content, diagnostics, parent, site, transclusion};
#[cfg(not(target_arch = "wasm32"))]
pub use mock::{MockGuard, MockHost, Recorded};

/// The generated bindings for the world `site:module/content-module@0.1.0`
/// (01 §4.1), used through [`prelude`], the wrappers and
/// [`export_module!`]. wit-bindgen's output needs `unsafe` (the canonical
/// ABI), so this module is the crate's one exception to
/// `unsafe_code = "deny"`; it holds no hand-written code.
#[doc(hidden)]
#[allow(unsafe_code)]
pub mod bindings {
    wit_bindgen::generate!({
        path: "../../wit",
        world: "content-module",
        // `export!` is used by `export_module!` in the module's own crate.
        pub_export_macro: true,
        // Lets tests compare WIT values.
        additional_derives: [PartialEq],
    });
}

/// The WIT types and the SDK items a module needs (01 §2.8).
pub mod prelude {
    pub use crate::bindings::site::module::assets::Asset;
    pub use crate::bindings::site::module::content::{AnnotatedEntry, Profile};
    pub use crate::bindings::site::module::site::EntrySummary;
    pub use crate::bindings::site::module::types::{
        Diagnostic, EntryId, HeadMeta, Html, Instance, Json, Output, Page, Query, Severity,
    };
    pub use crate::{Renderer, export_module};
}

/// Diagnostic codes the SDK itself reports.
pub mod codes {
    /// [`Instance::fields`](crate::prelude::Instance::fields): the header
    /// doesn't deserialize into the module's field type. An error.
    pub const E_FIELDS: &str = "E-FIELDS";
    /// Native only: no [`MockHost`](crate::MockHost) is installed on the
    /// thread, or it has no canned answer for the function called. An error;
    /// never seen in a built module.
    pub const E_MOCK_HOST: &str = "E-MOCK-HOST";
    /// What the host returns from `parent.render` and `parent.validate` in
    /// a module without a parent (01 §4.2: "an error stub when no parent").
    /// The module host defines it (phase 07 decision E); a module can test
    /// for it to act as a root.
    pub const E_MODULE_NO_PARENT: &str = "E-MODULE-NO-PARENT";
}

use prelude::{Diagnostic, Instance, Json, Output};

/// A content module's renderer: the three functions of the WIT interface
/// `renderer` (01 §2.5, §4.1). They are static, as in 01 §2.8: each
/// top-level call gets a fresh instance, so there is no state to keep
/// (01 §4.4 rule 5). Export the implementation with [`export_module!`].
pub trait Renderer {
    /// The field schema as JSON. `module build` writes it to `schema.json`,
    /// and install refuses a package whose `schema.json` differs (01 §2.1,
    /// §2.5). Returning `include_str!("../schema.json")` keeps the two equal
    /// by construction.
    fn describe() -> Json;

    /// Checks an instance. Every error blocks publishing (01 §2.5). The
    /// default reports nothing.
    fn validate(inst: &Instance) -> Vec<Diagnostic> {
        let _ = inst;
        Vec::new()
    }

    /// Renders an instance: at most one page plus aux files (M3, 01 §2.6).
    fn render(inst: Instance) -> Result<Output, Vec<Diagnostic>>;
}

/// Exports a [`Renderer`] as the module's `renderer` interface (01 §2.8).
///
/// Use it once per module crate, at the crate root:
/// `export_module!(MyRenderer);`. On `wasm32` it expands to wit-bindgen's
/// export glue inside a generated module that allows `unsafe_code`, so a
/// module crate whose lint table sets `unsafe_code = "deny"` compiles
/// without an `allow` of its own. On native targets it only checks that the
/// type implements [`Renderer`].
#[macro_export]
macro_rules! export_module {
    ($ty:ty) => {
        const _: () = $crate::__private::assert_renderer::<$ty>();

        #[cfg(target_arch = "wasm32")]
        #[doc(hidden)]
        type __ModuleSdkExport = $crate::__private::Exported<$ty>;

        /// wit-bindgen's export glue (`export_name` symbols and the
        /// canonical-ABI lifting) needs `unsafe`; nothing else is here.
        #[cfg(target_arch = "wasm32")]
        #[doc(hidden)]
        #[allow(unsafe_code)]
        mod __module_sdk_export {
            use super::__ModuleSdkExport;
            $crate::bindings::export!(__ModuleSdkExport with_types_in $crate::bindings);
        }
    };
}

/// Items [`export_module!`] expands to; not part of the API.
#[doc(hidden)]
pub mod __private {
    use std::fmt;
    use std::marker::PhantomData;

    use crate::Renderer;
    use crate::bindings::exports::site::module::renderer::Guest;
    use crate::prelude::{Diagnostic, Instance, Json, Output};

    /// Fails to compile unless `T` implements [`Renderer`].
    pub const fn assert_renderer<T: Renderer>() {}

    /// The wit-bindgen `Guest` for a [`Renderer`].
    pub struct Exported<T>(PhantomData<T>);

    impl<T> fmt::Debug for Exported<T> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("Exported")
        }
    }

    impl<T: Renderer> Guest for Exported<T> {
        fn describe() -> Json {
            T::describe()
        }

        fn validate(inst: Instance) -> Vec<Diagnostic> {
            T::validate(&inst)
        }

        fn render(inst: Instance) -> Result<Output, Vec<Diagnostic>> {
            T::render(inst)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::__private::Exported;
    use super::bindings::exports::site::module::renderer::Guest;
    use super::prelude::*;

    struct Fixed;

    impl Renderer for Fixed {
        fn describe() -> Json {
            "{\"fields\":[]}".into()
        }

        fn render(inst: Instance) -> Result<Output, Vec<Diagnostic>> {
            Ok(Output {
                page: Some(Page {
                    main: inst.path,
                    ..Page::default()
                }),
                aux_files: Vec::new(),
            })
        }
    }

    export_module!(Fixed);

    #[test]
    fn m4_exported_guest_forwards_to_the_renderer() {
        assert_eq!(<Exported<Fixed> as Guest>::describe(), "{\"fields\":[]}");
        let inst = Instance::new("01JTEST", "notes/a");
        assert_eq!(<Exported<Fixed> as Guest>::validate(inst.clone()), []);
        let out = <Exported<Fixed> as Guest>::render(inst).unwrap();
        assert_eq!(out.page.unwrap().main, "notes/a");
    }

    #[test]
    fn m6_no_parent_code_matches_the_module_host() {
        // The module host owns the code (phase 07 decision E); keep the
        // SDK's copy in step with it.
        let host = include_str!("../../module-host/src/codes.rs");
        assert!(host.contains(&format!(
            "pub const E_MODULE_NO_PARENT: &str = \"{}\";",
            super::codes::E_MODULE_NO_PARENT
        )));
    }
}
