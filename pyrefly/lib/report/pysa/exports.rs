/*
 * Copyright (c) Meta Platforms, Inc. and affiliates.
 *
 * This source code is licensed under the MIT license found in the
 * LICENSE file in the root directory of this source tree.
 */

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::ops::Not;

use dupe::Dupe;
use pyrefly_python::module_name::ModuleName;
use pyrefly_python::module_path::ModulePathDetails;
use pyrefly_types::types::Type;
use ruff_python_ast::name::Name;
use serde::Serialize;
use starlark_map::Hashed;

use crate::alt::types::class_metadata::ClassMro;
use crate::binding::binding::KeyClass;
use crate::binding::binding::KeyClassMetadata;
use crate::binding::binding::KeyExport;
use crate::export::exports::ExportLocation;
use crate::report::pysa::class::ClassId;
use crate::report::pysa::class::get_class_fields;
use crate::report::pysa::class::get_class_mro;
use crate::report::pysa::context::ModuleContext;
use crate::report::pysa::module::ModuleId;
use crate::report::pysa::types::string_for_type;

/// A name a module exports.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub enum ExportedName {
    /// Defined in the module itself, with its type as Pyrefly solves it, unpromoted,
    /// and whether it is `Final`.
    Defined {
        #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
        type_: Option<String>,
        #[serde(skip_serializing_if = "<&bool>::not")]
        is_final: bool,
    },
    /// Imported from another module, by its name there where it is imported under another
    /// name or by a star import.
    Imported {
        module: ModuleName,
        #[serde(skip_serializing_if = "Option::is_none")]
        name: Option<Name>,
    },
}

/// What other modules can see of a class the module defines: the type of each of its own
/// fields, methods and synthesized fields included, its metaclass, where it names one, and its
/// method resolution order, each ancestor with its type arguments, none where it is cyclic.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ExportedClass {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metaclass: Option<String>,
    pub mro: Option<Vec<String>>,
    pub fields: BTreeMap<Name, String>,
}

/// What other modules can see of a module, as Pyrefly solves it: each name it exports, the
/// names a star import of it binds, and each class it defines. Types are displayed with their
/// modules' names, as Pysa's type strings are, but never promoted, so a literal stays one.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PysaModuleExports {
    pub format_version: u32,
    pub module_id: ModuleId,
    pub module_name: ModuleName,
    pub source_path: ModulePathDetails,
    pub exports: BTreeMap<Name, ExportedName>,
    pub wildcard: BTreeSet<Name>,
    pub classes: BTreeMap<ClassId, ExportedClass>,
}

pub fn export_module_exports(
    context: &ModuleContext,
    source_path: ModulePathDetails,
) -> PysaModuleExports {
    let answers_context = &context.answers_context;
    let env = context.resolver.type_env();
    let display = |type_: &Type| string_for_type(env, type_);
    let exports = context
        .resolver
        .exports()
        .iter()
        .map(|(name, location)| {
            let exported = match location {
                ExportLocation::ThisModule(export) => ExportedName::Defined {
                    type_: answers_context
                        .bindings()
                        .key_to_idx_hashed_opt(Hashed::new(&KeyExport(name.clone())))
                        .and_then(|idx| answers_context.answers.get_idx(idx))
                        .map(display),
                    is_final: export.is_final,
                },
                ExportLocation::OtherModule(module, original) => ExportedName::Imported {
                    module: *module,
                    name: original.clone(),
                },
            };
            (name.clone(), exported)
        })
        .collect();
    let wildcard = context.resolver.wildcard().iter().cloned().collect();
    let mut classes = BTreeMap::new();
    for class_idx in answers_context.bindings().keys::<KeyClass>() {
        let Some(class) = answers_context
            .answers
            .get_idx(class_idx)
            .and_then(|class| class.0.dupe())
        else {
            continue;
        };
        let metadata = answers_context
            .answers
            .get_idx(
                answers_context
                    .bindings()
                    .key_to_idx(&KeyClassMetadata(class.index())),
            )
            .unwrap();
        let fields = get_class_fields(&class, answers_context)
            .map(|(name, field)| (name.into_owned(), display(&field.ty())))
            .collect();
        classes.insert(
            ClassId::from_class(&class),
            ExportedClass {
                metaclass: metadata
                    .custom_metaclass()
                    .map(|metaclass| display(&Type::ClassType(metaclass.clone()))),
                mro: match get_class_mro(&class, answers_context) {
                    ClassMro::Resolved { ancestors, .. } => Some(
                        ancestors
                            .iter()
                            .map(|ancestor| display(&Type::ClassType(ancestor.clone())))
                            .collect(),
                    ),
                    ClassMro::Cyclic => None,
                },
                fields,
            },
        );
    }
    PysaModuleExports {
        format_version: 1,
        module_id: answers_context.module_id,
        module_name: answers_context.module_info.name(),
        source_path,
        exports,
        wildcard,
        classes,
    }
}
