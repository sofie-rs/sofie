//! What the derives write that an app's code names, which no source file holds.

use std::path::{Path, PathBuf};

use syn::Token;
use syn::ext::IdentExt;

use crate::code::{Aggregate, Code, Function, InputDeclaration, TypeName};
use crate::effects::{Effects, Raised};
use crate::syntax::{last_name, line_of};

/// `#[to(Paid, action = pay, raises = OrderPaid)]`: the action the enum's derive writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoveAction {
    /// Where the derive writes it: beside the enum.
    pub path: Vec<String>,
    pub state: String,
    pub to: String,
    pub raises: Option<String>,
    pub file: PathBuf,
    pub line: usize,
}

#[derive(Default)]
pub(crate) struct Moves {
    pub(crate) to: Vec<String>,
    pub(crate) actions: Vec<MoveAction>,
}

/// A malformed attribute is the derive's to report; the model only reads.
pub(crate) fn moves_of(
    variant: &syn::Variant,
    state: &str,
    file: &Path,
    module_path: &[String],
) -> Moves {
    let mut moves = Moves::default();
    for attribute in variant
        .attrs
        .iter()
        .filter(|attribute| attribute.path().is_ident("to"))
    {
        let mut targets = Vec::new();
        let mut action = None;
        let mut raises = None;
        let _ = attribute.parse_nested_meta(|meta| {
            if !meta.input.peek(Token![=]) {
                targets.extend(last_name(&meta.path));
            } else if meta.path.is_ident("action") {
                action = Some(meta.value()?.call(syn::Ident::parse_any)?);
            } else {
                raises = last_name(&meta.value()?.parse()?);
            }
            Ok(())
        });
        if let (Some(action), [to]) = (action, targets.as_slice()) {
            moves.actions.push(MoveAction {
                path: [module_path, &[action.to_string()]].concat(),
                state: state.to_owned(),
                to: to.clone(),
                raises,
                file: file.to_path_buf(),
                line: line_of(&action),
            });
        }
        moves.to.extend(targets);
    }
    moves
}

impl Aggregate {
    /// Its own `factory.rs`, which keeps the derive from writing `Create` and `Update`.
    #[must_use]
    pub fn writes_factory(&self) -> bool {
        let is_root = self
            .file
            .file_stem()
            .is_some_and(|stem| stem == "mod" || stem == "lib" || stem == "main");
        let folder = match self.file.parent() {
            Some(parent) if is_root => parent.to_path_buf(),
            _ => self.file.with_extension(""),
        };
        folder.join("factory.rs").is_file() || folder.join("factory").join("mod.rs").is_file()
    }

    fn created_input(&self, name: String) -> InputDeclaration {
        let given = |field: &&crate::FieldDeclaration| {
            let field = Some(&field.name);
            field != self.owner.as_ref() && field != self.state.as_ref()
        };
        InputDeclaration {
            name,
            path: self.path.clone(),
            from: None,
            fields: self.fields.iter().filter(given).cloned().collect(),
            unconstrained: Vec::new(),
            creates: true,
            file: self.file.clone(),
            line: self.line,
        }
    }
}

impl InputDeclaration {
    /// As the app crate names it. A derived `CreateOrder` is reached through its aggregate, which
    /// the module exports, so the module need not export it too.
    #[must_use]
    pub fn type_path(&self, crate_name: &str) -> String {
        let path = format!("{crate_name}::{}", self.path.join("::"));
        if self.creates {
            return format!("<{path} as sofie::db::Create>::Input");
        }
        path
    }
}

impl Code {
    #[must_use]
    pub fn is_move_action(&self, handler: &[String]) -> bool {
        self.function(handler)
            .is_some_and(|function| self.moves.iter().any(|action| action.path == function.path))
    }

    /// Once every file is read, as an enum, its aggregate and the handlers may each have their own.
    pub(crate) fn add_derived(&mut self) {
        let mut inputs = Vec::new();
        for aggregate in &self.aggregates {
            for name in ["Create", "Update"].map(|verb| format!("{verb}{}", aggregate.name)) {
                let taken = self.functions.iter().any(|function| {
                    function
                        .arguments
                        .iter()
                        .any(|argument| argument.name == name)
                });
                let written = self.inputs.iter().any(|input| input.name == name);
                if taken && !written && !aggregate.writes_factory() {
                    inputs.push(aggregate.created_input(name));
                }
            }
        }
        self.inputs.extend(inputs);
        for action in &self.moves {
            if self
                .functions
                .iter()
                .any(|function| function.path == action.path)
            {
                continue;
            }
            let Some(record) = self.record_of(&action.state) else {
                continue;
            };
            let record = TypeName {
                name: record.to_owned(),
                arguments: Vec::new(),
            };
            self.functions.push(Function {
                path: action.path.clone(),
                arguments: vec![record.clone()],
                output: Some(TypeName {
                    name: "Result".to_owned(),
                    arguments: vec![record],
                }),
                renders: Vec::new(),
                doc: Some(format!("Moves the record to `{}`.", action.to)),
                effects: Effects {
                    raised: action
                        .raises
                        .iter()
                        .map(|event| Raised {
                            event: Some(event.clone()),
                            line: action.line,
                        })
                        .collect(),
                    ..Effects::default()
                },
                file: action.file.clone(),
                line: action.line,
            });
        }
    }

    fn record_of(&self, state: &str) -> Option<&str> {
        self.aggregates.iter().find_map(|aggregate| {
            let held = aggregate.state.as_ref()?;
            aggregate
                .fields
                .iter()
                .any(|field| field.name == *held && field.ty.name == state)
                .then_some(aggregate.name.as_str())
        })
    }
}
