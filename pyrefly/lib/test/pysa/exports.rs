/*
 * Copyright (c) Meta Platforms, Inc. and affiliates.
 *
 * This source code is licensed under the MIT license found in the
 * LICENSE file in the root directory of this source tree.
 */

use std::collections::BTreeMap;

use dupe::Dupe;
use pretty_assertions::assert_eq;
use pyrefly_python::module_name::ModuleName;
use ruff_python_ast::name::Name;

use crate::report::pysa::context::ModuleAnswersContext;
use crate::report::pysa::context::ModuleContext;
use crate::report::pysa::context::PysaResolver;
use crate::report::pysa::exports::ExportedClass;
use crate::report::pysa::exports::ExportedName;
use crate::report::pysa::exports::PysaModuleExports;
use crate::report::pysa::exports::export_module_exports;
use crate::report::pysa::module::ModuleIds;
use crate::test::pysa::utils::create_state_with_files;
use crate::test::pysa::utils::get_handle_for_module_name;

/// The exports of module `test`, beside the other modules given as `(module name, path, code)`.
fn exports_of(python_code: &str, files: &[(&str, &str, &str)]) -> PysaModuleExports {
    let state = create_state_with_files("test", python_code, files);
    let transaction = state.transaction();
    let handles = transaction.handles();
    let module_ids = ModuleIds::new(&handles);
    let handle = get_handle_for_module_name("test", &transaction);
    let resolver = PysaResolver::new_for_test(&transaction, &module_ids, handle.dupe(), &handles);
    let context = ModuleContext {
        answers_context: ModuleAnswersContext::create(handle.dupe(), &transaction, &module_ids),
        resolver: &resolver,
    };
    export_module_exports(&context, handle.path().details().clone())
}

fn defined(type_: &str) -> ExportedName {
    ExportedName::Defined {
        type_: Some(type_.to_owned()),
        is_final: false,
    }
}

fn names(exports: &[(&str, ExportedName)]) -> BTreeMap<Name, ExportedName> {
    exports
        .iter()
        .map(|(name, exported)| (Name::new(*name), exported.clone()))
        .collect()
}

#[test]
fn test_export_names_with_their_types() {
    let exports = exports_of(
        r#"
from typing import Final
import other
from other import helper as assist

LIMIT: Final = 10
count = 1

def make(x: int):
    return [x]
"#,
        &[("other", "other.py", "def helper() -> int: ...\n")],
    );
    assert_eq!(
        names(&[
            (
                "Final",
                ExportedName::Imported {
                    module: ModuleName::from_str("typing"),
                    name: None,
                },
            ),
            (
                "LIMIT",
                ExportedName::Defined {
                    type_: Some("typing.Literal[10]".to_owned()),
                    is_final: true,
                },
            ),
            (
                "assist",
                ExportedName::Imported {
                    module: ModuleName::from_str("other"),
                    name: Some(Name::new("helper")),
                },
            ),
            ("count", defined("int")),
            ("make", defined("(x: int) -> list[int]")),
            (
                "other",
                ExportedName::Imported {
                    module: ModuleName::from_str("other"),
                    name: None,
                },
            ),
        ]),
        // The module attributes every module has aside.
        exports
            .exports
            .into_iter()
            .filter(|(name, _)| !name.as_str().starts_with("__"))
            .collect(),
    );
    // Without `__all__`, a star import binds each name without a leading underscore.
    assert_eq!(
        vec![
            Name::new("Final"),
            Name::new("LIMIT"),
            Name::new("assist"),
            Name::new("count"),
            Name::new("make"),
            Name::new("other"),
        ],
        exports.wildcard.into_iter().collect::<Vec<_>>(),
    );
}

#[test]
fn test_export_wildcard_and_star_imports() {
    let exports = exports_of(
        r#"
from other import *
__all__ = ["helper", "own"]
own = "x"
"#,
        &[(
            "other",
            "other.py",
            "__all__ = [\"helper\"]\ndef helper() -> int: ...\n",
        )],
    );
    assert_eq!(
        Some(&ExportedName::Imported {
            module: ModuleName::from_str("other"),
            name: None,
        }),
        exports.exports.get(&Name::new("helper")),
    );
    assert_eq!(
        vec![Name::new("helper"), Name::new("own")],
        exports.wildcard.into_iter().collect::<Vec<_>>(),
    );
}

#[test]
fn test_export_class_fields_and_metaclass() {
    let exports = exports_of(
        r#"
import functools

class Meta(type):
    pass

class C(list[int], metaclass=Meta):
    x: int = 0

    def __init__(self) -> None:
        self.y = ""

    @functools.cache
    def total(self) -> int:
        return 1
"#,
        &[],
    );
    let classes: Vec<_> = exports.classes.into_values().collect();
    assert_eq!(
        vec![
            ExportedClass {
                metaclass: None,
                mro: Some(vec!["type".to_owned()]),
                fields: BTreeMap::new(),
            },
            ExportedClass {
                metaclass: Some("test.Meta".to_owned()),
                // Each ancestor with its type arguments.
                mro: Some(
                    [
                        "list[int]",
                        "typing.MutableSequence[int]",
                        "typing.Sequence[int]",
                        "typing.Reversible[int]",
                        "typing.Collection[int]",
                        "typing.Iterable[int]",
                        "typing.Container",
                    ]
                    .map(str::to_owned)
                    .to_vec(),
                ),
                fields: [
                    ("__init__", "(self: typing.Self@test.C) -> None"),
                    ("total", "functools._lru_cache_wrapper[int]"),
                    ("x", "int"),
                    ("y", "str"),
                ]
                .into_iter()
                .map(|(name, type_)| (Name::new(name), type_.to_owned()))
                .collect(),
            },
        ],
        classes,
    );
}
