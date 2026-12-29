//! Export to [KDL](https://kdl.dev).
//!
//! Unlike JSON, YAML or TOML, KDL has no arrays or maps: a document is trees of named nodes,
//! optionally decorated with arguments and properties. So a Nickel value exported to KDL must
//! itself be tree-shaped, as specified by the `std.kdl.Document` contract. The exported value
//! needn't have been checked against it: a field that the contract would default is treated as
//! empty.
//!
//! Properties are written in alphabetical order.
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
