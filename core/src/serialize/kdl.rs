//! Export to and import from [KDL](https://kdl.dev).
//!
//! Unlike JSON, YAML or TOML, KDL has no arrays or maps: a document is trees of named nodes,
//! optionally decorated with arguments and properties. So a Nickel value exported to KDL must
//! itself be tree-shaped, as specified by the `std.kdl.Document` contract. The exported value
//! needn't have been checked against it: a field that the contract would default is treated as
//! empty.
//!
//! Properties are written in alphabetical order.
//!
//! Import produces every field that the contract would default, so that imported values are
//! already in the contract's normal form. Of several properties with the same name, the rightmost
//! wins, as the KDL specification says.
use super::{
    NickelPointerElem,
    float::{MINUS_INF_TAG, NOT_A_NUMBER_TAG, PLUS_INF_TAG},
};
use crate::{
    error::{ExportErrorKind, PointedExportErrorData},
    eval::value::{Container, EnumVariantData, NickelValue, ValueContentRef},
    identifier::Ident,
};

use kdl::{KdlDocument, KdlEntry, KdlNode, KdlValue};

pub use load::{load_kdl, load_kdl_value};

type Result<T> = std::result::Result<T, PointedExportErrorData>;

/// Converts a fully evaluated Nickel value to a KDL document.
pub fn to_document(value: &NickelValue) -> Result<KdlDocument> {
    let mut result = document(value);

    // The path of an error is built bottom-up.
    if let Err(PointedExportErrorData { path, .. }) = &mut result {
        path.0.reverse();
    }

    result
}

fn document(value: &NickelValue) -> Result<KdlDocument> {
    let mut doc = KdlDocument::new();

    for (index, elt) in array(value, "an array of nodes")?.into_iter().enumerate() {
        doc.nodes_mut().push(node(elt).map_err(at_index(index))?);
    }

    Ok(doc)
}

fn node(value: &NickelValue) -> Result<KdlNode> {
    let fields = closed_record(
        value,
        "a node",
        &["type", "name", "arguments", "properties", "children"],
    )?;
    let (name_id, name) = field(&fields, "name")
        .ok_or_else(|| error(value, "a node, but the field `name` is missing"))?;
    let mut node = KdlNode::new(string(name).map_err(at(name_id))?);

    if let Some((id, ty)) = field(&fields, "type") {
        node.set_ty(string(ty).map_err(at(id))?);
    }

    if let Some((id, args)) = field(&fields, "arguments") {
        let args = array(args, "an array of values").map_err(at(id))?;

        for (index, arg) in args.into_iter().enumerate() {
            node.push(
                entry(arg, KdlEntry::new)
                    .map_err(at_index(index))
                    .map_err(at(id))?,
            );
        }
    }

    if let Some((id, props)) = field(&fields, "properties") {
        let mut props = record(props, "a record of values").map_err(at(id))?;
        props.sort_by(|(key1, _), (key2, _)| key1.label().cmp(key2.label()));

        for (key, prop) in props {
            node.push(
                entry(prop, |value| KdlEntry::new_prop(key.label(), value))
                    .map_err(at(key))
                    .map_err(at(id))?,
            );
        }
    }

    if let Some((id, children)) = field(&fields, "children") {
        let children = document(children).map_err(at(id))?;

        if !children.nodes().is_empty() {
            node.set_children(children);
        }
    }

    Ok(node)
}

/// Converts an argument or a property, given how to make an entry out of its value.
fn entry(value: &NickelValue, mk_entry: impl FnOnce(KdlValue) -> KdlEntry) -> Result<KdlEntry> {
    let fields = closed_record(value, "a value", &["type", "value"])?;
    let (inner_id, inner) = field(&fields, "value")
        .ok_or_else(|| error(value, "a value, but the field `value` is missing"))?;
    let mut entry = mk_entry(kdl_value(inner).map_err(at(inner_id))?);

    if let Some((id, ty)) = field(&fields, "type") {
        entry.set_ty(string(ty).map_err(at(id))?);
    }

    Ok(entry)
}

fn kdl_value(value: &NickelValue) -> Result<KdlValue> {
    match value.content_ref() {
        ValueContentRef::Null => Ok(KdlValue::Null),
        ValueContentRef::Bool(b) => Ok(KdlValue::Bool(b)),
        ValueContentRef::String(s) => Ok(KdlValue::String(s.to_string())),
        ValueContentRef::Number(n) => Ok(match i128::try_from(n) {
            Ok(i) => KdlValue::Integer(i),
            Err(_) => KdlValue::Float(n.to_f64()),
        }),
        ValueContentRef::EnumVariant(EnumVariantData { tag, arg: None }) => match tag.label() {
            PLUS_INF_TAG => Ok(KdlValue::Float(f64::INFINITY)),
            MINUS_INF_TAG => Ok(KdlValue::Float(f64::NEG_INFINITY)),
            NOT_A_NUMBER_TAG => Ok(KdlValue::Float(f64::NAN)),
            _ => Err(error(value, "a string, a number, a boolean or null")),
        },
        _ => Err(error(value, "a string, a number, a boolean or null")),
    }
}

fn string(value: &NickelValue) -> Result<String> {
    value
        .as_string()
        .map(|s| s.to_string())
        .ok_or_else(|| error(value, "a string"))
}

fn array<'a>(value: &'a NickelValue, expected: &str) -> Result<Vec<&'a NickelValue>> {
    match value.as_array() {
        Some(Container::Empty) => Ok(Vec::new()),
        Some(Container::Alloc(data)) => Ok(data.array.iter().collect()),
        None => Err(error(value, expected)),
    }
}

/// The exported fields of a record.
fn record<'a>(value: &'a NickelValue, expected: &str) -> Result<Vec<(Ident, &'a NickelValue)>> {
    match value.as_record() {
        Some(Container::Empty) => Ok(Vec::new()),
        Some(Container::Alloc(data)) => data
            .iter_serializable()
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|err| {
                ExportErrorKind::Other(format!("missing field definition for `{}`", err.id)).into()
            }),
        None => Err(error(value, expected)),
    }
}

/// The exported fields of a record, which must be among `allowed`.
fn closed_record<'a>(
    value: &'a NickelValue,
    expected: &str,
    allowed: &[&str],
) -> Result<Vec<(Ident, &'a NickelValue)>> {
    let fields = record(value, expected)?;

    match fields.iter().find(|(id, _)| !allowed.contains(&id.label())) {
        Some((id, _)) => Err(error(
            value,
            &format!("{expected}, but it has an unknown field `{id}`"),
        )),
        None => Ok(fields),
    }
}

fn field<'a>(fields: &[(Ident, &'a NickelValue)], name: &str) -> Option<(Ident, &'a NickelValue)> {
    fields.iter().find(|(id, _)| id.label() == name).copied()
}

/// Adds a field to the path of an error.
fn at(id: Ident) -> impl Fn(PointedExportErrorData) -> PointedExportErrorData {
    move |err| err.with_elem(NickelPointerElem::Field(id))
}

/// Adds an array index to the path of an error.
fn at_index(index: usize) -> impl Fn(PointedExportErrorData) -> PointedExportErrorData {
    move |err| err.with_elem(NickelPointerElem::Index(index))
}

fn error(value: &NickelValue, expected: &str) -> PointedExportErrorData {
    ExportErrorKind::KdlStructure {
        value: value.clone(),
        expected: expected.to_owned(),
    }
    .into()
}

mod load {
    use super::super::{ast_to_term, float};
    use crate::{
        error::ParseError,
        eval::value::NickelValue,
        files::FileId,
        position::{PosTable, RawSpan, TermPos},
    };

    use codespan::ByteIndex;
    use kdl::{KdlDocument, KdlEntry, KdlError, KdlIdentifier, KdlNode, KdlValue};
    use miette::SourceSpan;
    use nickel_lang_parser::ast::{
        Ast, AstAlloc, Node,
        builder::{Field, Record},
    };
    use std::collections::BTreeMap;

    /// Parses a KDL document and converts it to an [`Ast`].
    ///
    /// If `file_id` is provided, the `Ast` has its positions filled out.
    pub fn load_kdl<'ast>(
        alloc: &'ast AstAlloc,
        s: &str,
        file_id: Option<FileId>,
    ) -> Result<Ast<'ast>, ParseError> {
        let doc = KdlDocument::parse_v2(s).map_err(|err| parse_error(err, file_id))?;
        Ok(Loader { alloc, file_id }.document(&doc))
    }

    /// Parses a KDL document and converts it to a [`NickelValue`].
    ///
    /// If `file_id` is provided, the `NickelValue` has its positions filled out.
    pub fn load_kdl_value(
        pos_table: &mut PosTable,
        s: &str,
        file_id: Option<FileId>,
    ) -> Result<NickelValue, ParseError> {
        let alloc = AstAlloc::new();
        Ok(ast_to_term(pos_table, load_kdl(&alloc, s, file_id)?))
    }

    /// Reports the first of the errors of the KDL parser.
    fn parse_error(err: KdlError, file_id: Option<FileId>) -> ParseError {
        let diagnostic = err.diagnostics.first();
        let msg = diagnostic.map_or_else(|| err.to_string(), |d| d.to_string());
        let span = file_id.zip(diagnostic).map(|(id, d)| raw_span(id, d.span));

        ParseError::ExternalFormatError("kdl".to_owned(), msg, span)
    }

    fn raw_span(src_id: FileId, span: SourceSpan) -> RawSpan {
        RawSpan {
            src_id,
            start: ByteIndex(span.offset() as u32),
            end: ByteIndex((span.offset() + span.len()) as u32),
        }
    }

    struct Loader<'ast> {
        alloc: &'ast AstAlloc,
        file_id: Option<FileId>,
    }

    impl<'ast> Loader<'ast> {
        fn document(&self, doc: &KdlDocument) -> Ast<'ast> {
            let nodes: Vec<_> = doc.nodes().iter().map(|node| self.node(node)).collect();
            self.at(doc.span(), self.alloc.array(nodes))
        }

        fn node(&self, node: &KdlNode) -> Ast<'ast> {
            let entries = node.entries().iter();
            let arguments: Vec<_> = entries
                .clone()
                .filter(|entry| entry.name().is_none())
                .map(|entry| self.entry(entry))
                .collect();
            // Of several properties with the same name, the map keeps the last.
            let properties: BTreeMap<_, _> = entries
                .filter_map(|entry| Some((entry.name()?.value(), self.entry(entry))))
                .collect();
            let children = match node.children() {
                Some(children) => self.document(children),
                None => self.alloc.array([]).into(),
            };
            let fields = [
                ("name", self.identifier(node.name())),
                ("arguments", self.alloc.array(arguments).into()),
                ("properties", self.record(None, properties)),
                ("children", children),
            ];

            self.at(node.span(), self.record(node.ty(), fields))
        }

        fn entry(&self, entry: &KdlEntry) -> Ast<'ast> {
            let value = match entry.value() {
                KdlValue::String(s) => self.alloc.string(s),
                KdlValue::Integer(i) => self.alloc.number((*i).into()),
                KdlValue::Float(f) => float::ast::deserialize_float(self.alloc, *f),
                KdlValue::Bool(b) => Node::Bool(*b),
                KdlValue::Null => Node::Null,
            };
            let fields = [("value", self.at(entry.span(), value))];

            self.at(entry.span(), self.record(entry.ty(), fields))
        }

        /// Builds a record, with an additional `type` field if there is a type annotation.
        fn record<'a>(
            &self,
            ty: Option<&KdlIdentifier>,
            fields: impl IntoIterator<Item = (&'a str, Ast<'ast>)>,
        ) -> Ast<'ast> {
            let ty = ty.map(|ty| ("type", self.identifier(ty)));
            let fields = ty.into_iter().chain(fields);

            Record::from_iterator(
                self.alloc,
                fields.map(|(name, value)| Field::name(name).value(value)),
            )
            .build(self.alloc)
        }

        fn identifier(&self, id: &KdlIdentifier) -> Ast<'ast> {
            self.at(id.span(), self.alloc.string(id.value()))
        }

        /// Sets the position of a node.
        fn at(&self, span: SourceSpan, ast: impl Into<Ast<'ast>>) -> Ast<'ast> {
            let pos = self
                .file_id
                .map_or(TermPos::None, |id| raw_span(id, span).into());
            ast.into().with_pos(pos)
        }
    }
}
