use log::debug;
use lsp_server::{RequestId, Response, ResponseError};
use lsp_types::{CompletionItemKind, CompletionParams};
use nickel_lang_core::{
    ast::{
        Ast, Import, Node,
        pretty::Allocator,
        primop::PrimOp,
        record::{FieldMetadata, FieldPathElem},
        typ::Type,
    },
    cache::{self, InputFormat},
    combine::Combine,
    identifier::Ident,
    position::{RawPos, RawSpan},
};

use pretty::{DocBuilder, Pretty};

use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    ffi::OsStr,
    io,
    iter::Extend,
    path::PathBuf,
};

use crate::{
    analysis::Analysis,
    field_walker::{FieldResolver, Record},
    server::Server,
    world::World,
};

// Bounds on the depth and total size of the contracts that we'll format for completion
// details.
const DEPTH_BOUND: usize = 2;
const SIZE_BOUND: usize = 32;

/// Filter out completion items that contain the cursor position.
///
/// In situations like
///
/// ```nickel
///  { foo, ba }
/// #         ^cursor
/// ```
///
/// we don't want to offer "ba" as a completion.
fn remove_myself<'ast>(
    items: impl Iterator<Item = CompletionItem<'ast>>,
    cursor: RawPos,
) -> impl Iterator<Item = CompletionItem<'ast>> {
    items.filter(move |it| it.ident_pos.is_none_or(|span| !span.contains(cursor)))
}

/// Combine duplicate items: take all items that share the same completion text, and
/// combine their documentation strings by removing duplicate documentation and concatenating
/// what's left.
fn combine_duplicates<'ast>(
    items: impl Iterator<Item = CompletionItem<'ast>>,
) -> Vec<lsp_types::CompletionItem> {
    let mut grouped = HashMap::<String, CompletionItem>::new();
    for item in items {
        grouped
            .entry(item.label.clone())
            .and_modify(|old| *old = Combine::combine(old.clone(), item.clone()))
            .or_insert(item);
    }

    grouped.into_values().map(From::from).collect()
}

fn extract_static_path<'ast>(mut ast: &'ast Ast<'ast>) -> (&'ast Ast<'ast>, Vec<Ident>) {
    let mut path = Vec::new();

    loop {
        if let Node::PrimOpApp {
            op: PrimOp::RecordStatAccess(id),
            args: [parent],
        } = &ast.node
        {
            path.push(id.ident());
            ast = parent;
        } else {
            path.reverse();
            return (ast, path);
        }
    }
}

// Try to interpret `ast` as a record path to offer completions for.
fn sanitize_record_path_for_completion<'ast>(ast: &Ast<'ast>) -> Option<&'ast Ast<'ast>> {
    if let Node::PrimOpApp {
        op: PrimOp::RecordStatAccess(_),
        args: [parent],
    } = &ast.node
    {
        // For completing record paths, we discard the last path element: if we're
        // completing `foo.bar.bla`, we only look at `foo.bar` to find the completions.
        Some(parent)
    } else {
        None
    }
}

fn to_short_string(typ: &Type<'_>) -> String {
    let alloc = Allocator::bounded(DEPTH_BOUND, SIZE_BOUND);
    let doc: DocBuilder<_, ()> = typ.pretty(&alloc);
    pretty::Doc::pretty(&doc, 80).to_string()
}

#[derive(Default, Debug, PartialEq, Clone)]
pub struct CompletionItem<'ast> {
    pub label: String,
    /// Metadata are stored as [std::borrow::Cow] values, because they can come from either from
    /// [nickel_lang_core::ast::LetMetadata] or
    /// [nickel_lang_core::ast::record::FieldMetadata]. For simplicity, we convert
    /// everything to [nickel_lang_core::ast::record::FieldMetadata], which means that we
    /// might need to allocate new metadata on the spot.
    pub metadata: Vec<Cow<'ast, FieldMetadata<'ast>>>,
    /// The position of the completed identifier, when there's a single identifier for the
    /// completion. See [remove_myself].
    pub ident_pos: Option<RawSpan>,
}

impl Combine for CompletionItem<'_> {
    fn combine(mut left: Self, mut right: Self) -> Self {
        left.metadata.append(&mut right.metadata);
        left.ident_pos = left.ident_pos.or(right.ident_pos);
        left
    }
}

impl From<CompletionItem<'_>> for lsp_types::CompletionItem {
    fn from(my: CompletionItem) -> Self {
        // The details are the type and contract annotations.
        let mut detail: Vec<_> = my
            .metadata
            .iter()
            .flat_map(|m| {
                m.as_ref()
                    .annotation
                    .typ
                    .iter()
                    .map(|ty| to_short_string(ty))
                    .chain(m.annotation.contracts.iter().map(|c| to_short_string(c)))
            })
            .collect();
        detail.sort();
        detail.dedup();
        let detail = detail.join("\n");

        let mut doc: Vec<_> = my.metadata.iter().filter_map(|m| m.doc).collect();
        doc.sort();
        doc.dedup();
        // Docs are likely to be longer than types/contracts, so put
        // a blank line between them.
        let doc = doc.join("\n\n");

        Self {
            label: my.label,
            detail: (!detail.is_empty()).then_some(detail),
            kind: Some(CompletionItemKind::PROPERTY),
            documentation: (!doc.is_empty()).then_some(lsp_types::Documentation::MarkupContent(
                lsp_types::MarkupContent {
                    kind: lsp_types::MarkupKind::Markdown,
                    value: doc,
                },
            )),
            ..Default::default()
        }
    }
}

fn record_path_completion<'ast>(
    ast: &'ast Ast<'ast>,
    world: &'ast World,
) -> Vec<CompletionItem<'ast>> {
    log::info!("term based completion path: {ast:?}");

    let (start_term, path) = extract_static_path(ast);

    let defs = FieldResolver::new(world).resolve_path(start_term, path.iter().copied());
    defs.iter().flat_map(Record::completion_items).collect()
}

/// Try to complete a field name in a record, like in
///
/// ```
/// { bar = 1, foo }
///               ^cursor
/// ```
///
/// In this situation we don't care about the environment, but we do care about
/// contracts and merged records.
///
/// If `path` is non-empty, instead of completing fields of `rt` we complete
/// the fields of `rt.<path>`. For example, in a situation like:
///
/// ```
/// { bar = 1, foo.blah.ba }
///                       ^cursor
/// ```
///
/// or
///
/// ```
/// { bar = 1, foo.blah.ba. }
///                        ^cursor
/// ```
fn field_completion<'ast>(
    ast: &'ast Ast<'ast>,
    world: &'ast World,
    path: &[Ident],
) -> Vec<CompletionItem<'ast>> {
    log::info!("field completion for {ast}");
    let resolver = FieldResolver::new(world);
    let mut records = resolver.resolve_record(ast);

    // Look for identifiers that are "in scope" because they're in a cousin that gets merged
    // into us. For example, when completing
    //
    // { child = { } } | { child | { foo | Number } }
    //            ^
    // here, we want to offer "foo" as a completion.
    records.extend(resolver.cousin_records(ast));

    if path.is_empty() {
        // Avoid some work and allocations if there's no path to resolve further.
        records.iter().flat_map(Record::completion_items).collect()
    } else {
        let containers = resolver.resolve_containers_at_path(records, path.iter().copied());

        containers
            .into_iter()
            .filter_map(|c| Record::try_from(c).ok())
            .flat_map(|r| r.completion_items())
            .collect()
    }
}

fn env_completion<'ast>(ast: &'ast Ast<'ast>, world: &'ast World) -> Vec<CompletionItem<'ast>> {
    log::info!("env completion for {ast}");
    let env = world.analysis_reg.get_env(ast);
    env.map(|env| {
        env.iter_elems()
            .map(|(_, def_with_path)| def_with_path.completion_item())
            .collect()
    })
    .unwrap_or_default()
}

/// Completion when the cursor is on a parse error node.
///
/// The parser represents incomplete field paths with an error node in place of the missing field
/// name, spanning the `.` that precedes it. This node is:
///
/// - the field of a dynamic access, as in `foo.bar.<cursor>`, in which case we complete the fields
///   of `foo.bar`;
/// - the last element of the path of a field definition, as in `{ foo.bar.<cursor> }`, in which
///   case we complete the fields at `foo.bar` in the record, as for `{ foo.bar.b<cursor> = 1 }`.
///
/// Otherwise, we complete with the identifiers in scope.
fn parse_error_completion<'ast>(
    err: &'ast Ast<'ast>,
    analysis: &'ast Analysis<'ast>,
    world: &'ast World,
) -> Vec<CompletionItem<'ast>> {
    match analysis.parent_lookup.parent(err).map(|parent| parent.ast) {
        Some(Ast {
            node:
                Node::PrimOpApp {
                    op: PrimOp::RecordGet,
                    args: [field, record],
                },
            ..
        }) if std::ptr::eq(field, err) => record_path_completion(record, world),
        Some(
            record @ Ast {
                node: Node::Record(record_data),
                ..
            },
        ) => {
            let path_prefix = record_data.field_defs.iter().find_map(|field_def| {
                let index = field_def.path.iter().position(
                    |elem| matches!(elem, FieldPathElem::Expr(expr) if std::ptr::eq(expr, err)),
                )?;

                // If there is a dynamic field in the prefix, we can't say anything useful.
                Some(
                    field_def.path[..index]
                        .iter()
                        .map(|elem| Some(elem.try_as_ident()?.ident()))
                        .collect::<Option<Vec<_>>>(),
                )
            });

            match path_prefix {
                Some(Some(path)) => field_completion(record, world, &path),
                Some(None) => Vec::new(),
                // The error isn't in a field path, but for example in a field value.
                None => env_completion(err, world),
            }
        }
        _ => env_completion(err, world),
    }
}

pub fn handle_completion(
    params: CompletionParams,
    id: RequestId,
    server: &mut Server,
) -> Result<(), ResponseError> {
    fn to_lsp_types_items(
        items: Vec<CompletionItem<'_>>,
        pos: RawPos,
    ) -> Vec<lsp_types::CompletionItem> {
        combine_duplicates(remove_myself(items.into_iter(), pos))
    }

    // The way indexing works here is that if the input file is
    //
    // foo‸
    //
    // then the cursor (denoted by ‸) is at index 3 and the span of foo is [0,
    // 3), which does not contain the cursor. For most purposes we're interested
    // in querying information about foo, so to do that we use the position just
    // *before* the cursor.
    let cursor = server.world.position(&params.text_document_position)?;
    let fixed_cursor = RawPos {
        index: (cursor.index.0.saturating_sub(1)).into(),
        ..cursor
    };
    let trigger = params
        .context
        .as_ref()
        .and_then(|context| context.trigger_character.as_deref());

    let analysis = server
        .world
        .analysis_reg
        .get_or_err(fixed_cursor.src_id)?
        .analysis();
    let ident_data = analysis.position_lookup.ident_data_at(fixed_cursor.index);
    let ast = analysis.position_lookup.at(fixed_cursor.index);

    let path_term = ast.and_then(|ast| sanitize_record_path_for_completion(ast));

    let completions = if let Some(path_term) = path_term {
        record_path_completion(path_term, &server.world)
    } else {
        match ast.as_ref() {
            Some(Ast {
                node: Node::Import(Import::Path { path: import, .. }),
                pos: _,
            }) => {
                // Don't respond with anything if trigger is a `.`, as that may be the
                // start of a relative file path `./`, or the start of a file extension
                if !matches!(trigger, Some(".")) {
                    let completions =
                        handle_import_completion(import, &params, server).unwrap_or_default();
                    server.reply(Response::new_ok(id.clone(), completions));
                }
                return Ok(());
            }
            Some(
                err @ Ast {
                    node: Node::ParseError(_),
                    pos: _,
                },
            ) => parse_error_completion(err, analysis, &server.world),
            Some(
                record @ Ast {
                    node: Node::Record(..),
                    pos: _,
                },
            ) if ident_data.is_some() => {
                // unwrap(): if we are in this branch, the guard ensures `ident_data.is_some()`.
                let ident_data = ident_data.unwrap();

                // If we're completing a non-field identifier (function parameter, for example),
                // we'll use an empty path (we want to top-level fields of a potential definition).
                //
                // However, if we're completing a piecewise field definition such as `{
                // foo.bar.b<cursor> = value }`, we want fields at the `foo.bar` path in the parent
                // and the cousins. For that, we extract the strict prefix of the field def piece's
                // path. If there is any dynamic field in the prefix, we return nothing.
                if let Some(field_def_piece) = ident_data.field_def {
                    field_def_piece
                        .path_in_parent()
                        .map(|path| field_completion(record, &server.world, &path))
                        .unwrap_or_default()
                } else {
                    field_completion(record, &server.world, &[])
                }
            }
            Some(ast) => env_completion(ast, &server.world),
            None => Vec::new(),
        }
    };

    let completions = to_lsp_types_items(completions, fixed_cursor);
    server.reply(Response::new_ok(id.clone(), completions));
    Ok(())
}

fn handle_import_completion(
    import: &OsStr,
    params: &CompletionParams,
    server: &Server,
) -> io::Result<Vec<lsp_types::CompletionItem>> {
    debug!("handle import completion");

    let current_file = params
        .text_document_position
        .text_document
        .uri
        .to_file_path()
        .unwrap();
    let current_file = cache::normalize_path(current_file)?;

    let mut current_path = current_file.clone();
    current_path.pop();
    current_path.push(import);

    #[derive(Eq, PartialEq, Hash)]
    struct Entry {
        path: PathBuf,
        file: bool,
    }

    let mut entries = HashSet::new();

    let dir = std::fs::read_dir(&current_path)?;
    let dir_entries = dir
        .filter_map(|i| i.ok().and_then(|d| d.file_type().ok().zip(Some(d))))
        .map(|(file_type, entry)| Entry {
            path: entry.path(),
            file: file_type.is_file(),
        });

    let cached_entries = server
        .world
        .file_uris
        .values()
        .filter_map(|uri| uri.to_file_path().ok())
        .filter(|path| path.starts_with(&current_path))
        .map(|path| Entry { path, file: true });

    entries.extend(dir_entries);
    entries.extend(cached_entries);

    let completions = entries
        .iter()
        .filter(|Entry { path, file }| {
            // don't try to import a file into itself
            cache::normalize_path(path).unwrap_or_default() != current_file
                // check that file is importable
                && (!*file || InputFormat::from_path(path).is_some())
        })
        .map(|entry| {
            let kind = if entry.file {
                CompletionItemKind::FILE
            } else {
                CompletionItemKind::FOLDER
            };
            lsp_types::CompletionItem {
                label: entry
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string(),
                kind: Some(kind),
                ..Default::default()
            }
        })
        .collect::<Vec<_>>();
    Ok(completions)
}
