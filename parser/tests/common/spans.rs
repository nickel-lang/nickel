//! Span invariants that any parser should uphold.
//!
//! For every node carrying an original position (`TermPos::Original`), both for terms and types:
//!
//! 1. The span is well-formed: `start <= end`, within the source, on UTF-8 boundaries.
//! 2. The span is included in the span of the closest ancestor (of the same kind: term or type)
//!    that has an original position.
//!
//! Nodes without positions (typically generated during desugaring) are transparent: their
//! children are checked against the closest positioned ancestor.

use nickel_lang_parser::{
    ast::{Ast, Node, typ::Type},
    position::{RawSpan, TermPos},
    traverse::{TraverseAlloc, TraverseControl},
    typ::TypeF,
};

#[derive(Debug, Clone)]
pub struct Violation {
    pub kind: &'static str,
    pub span: RawSpan,
    pub parent: Option<(&'static str, RawSpan)>,
    pub reason: &'static str,
}

impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let range = |span: RawSpan| format!("{}..{}", span.start.to_usize(), span.end.to_usize());

        write!(f, "{}: {} at {}", self.reason, self.kind, range(self.span))?;
        if let Some((kind, span)) = self.parent {
            write!(f, " (parent {kind} at {})", range(span))?;
        }
        Ok(())
    }
}

pub fn check<'ast>(ast: &'ast Ast<'ast>, source: &str) -> Vec<Violation> {
    let mut violations = Vec::new();

    // Terms
    ast.traverse_ref(
        &mut |ast: &Ast<'_>, parent: &Option<(&'static str, RawSpan)>| match check_node(
            node_kind(&ast.node),
            ast.pos,
            *parent,
            source,
        ) {
            Ok(Some(this)) => TraverseControl::<_, ()>::ContinueWithScope(Some(this)),
            Ok(None) => TraverseControl::Continue,
            Err(violation) => {
                violations.push(violation);
                TraverseControl::Continue
            }
        },
        &None,
    );

    // Types. They are reached through `Node::Type` only; types in annotations are covered when
    // those annotations are parsed on their own as mined `FixedType` cases.
    TraverseAlloc::<Type<'_>>::traverse_ref(
        ast,
        &mut |typ: &Type<'_>, parent: &Option<(&'static str, RawSpan)>| match check_node(
            type_kind(&typ.typ),
            typ.pos,
            *parent,
            source,
        ) {
            Ok(Some(this)) => TraverseControl::<_, ()>::ContinueWithScope(Some(this)),
            Ok(None) => TraverseControl::Continue,
            Err(violation) => {
                violations.push(violation);
                TraverseControl::Continue
            }
        },
        &None,
    );

    violations
}

/// Check one node. Returns the node's kind and span to use as the parent of its children, if it
/// has an original position.
fn check_node(
    kind: &'static str,
    pos: TermPos,
    parent: Option<(&'static str, RawSpan)>,
    source: &str,
) -> Result<Option<(&'static str, RawSpan)>, Violation> {
    let TermPos::Original(span) = pos else {
        return Ok(None);
    };

    let (start, end) = (span.start.to_usize(), span.end.to_usize());
    let violation = |reason| Violation {
        kind,
        span,
        parent,
        reason,
    };

    if start > end {
        return Err(violation("inverted span"));
    }
    if end > source.len() {
        return Err(violation("span out of the source"));
    }
    if !source.is_char_boundary(start) || !source.is_char_boundary(end) {
        return Err(violation("span not on a char boundary"));
    }
    if let Some((_, parent_span)) = parent
        && (start < parent_span.start.to_usize() || end > parent_span.end.to_usize())
    {
        return Err(violation("span escapes its parent"));
    }

    Ok(Some((kind, span)))
}

fn node_kind(node: &Node<'_>) -> &'static str {
    match node {
        Node::Null => "Null",
        Node::Bool(_) => "Bool",
        Node::Number(_) => "Number",
        Node::String(_) => "String",
        Node::StringChunks(_) => "StringChunks",
        Node::Fun { .. } => "Fun",
        Node::Let { .. } => "Let",
        Node::App { .. } => "App",
        Node::Var(_) => "Var",
        Node::EnumVariant { .. } => "EnumVariant",
        Node::Record(_) => "Record",
        Node::IfThenElse { .. } => "IfThenElse",
        Node::Match(_) => "Match",
        Node::Array(_) => "Array",
        Node::PrimOpApp { .. } => "PrimOpApp",
        Node::Annotated { .. } => "Annotated",
        Node::Import(_) => "Import",
        Node::Type(_) => "Type",
        Node::ParseError(_) => "ParseError",
    }
}

fn type_kind<Ty, RRows, ERows, Te>(typ: &TypeF<Ty, RRows, ERows, Te>) -> &'static str {
    match typ {
        TypeF::Dyn => "Dyn",
        TypeF::Number => "Number",
        TypeF::Bool => "Bool",
        TypeF::String => "String",
        TypeF::Symbol => "Symbol",
        TypeF::ForeignId => "ForeignId",
        TypeF::Contract(_) => "Contract",
        TypeF::Arrow(..) => "Arrow",
        TypeF::Var(_) => "Var",
        TypeF::Forall { .. } => "Forall",
        TypeF::Enum(_) => "Enum",
        TypeF::Record(_) => "Record",
        TypeF::Dict { .. } => "Dict",
        TypeF::Array(_) => "Array",
        TypeF::Wildcard(_) => "Wildcard",
    }
}
