//! Annotations: types, contracts and metadata.

use super::{
    ParseResult, Parser,
    token::{ANNOT_START, FIELD_METADATA, T, TokenKind, TokenSet},
};

use crate::{
    ast::{Annotation, LetMetadata, MergePriority, record::FieldMetadata, typ::Type},
    combine::CombineAlloc,
};

/// The rule for the types of an annotation: [Parser::typ] or [Parser::fixed_type].
type TypeRule<'ast, P> = fn(&mut P) -> ParseResult<Type<'ast>>;

impl<'ast> Parser<'_, 'ast, '_> {
    /// `annot = annot_atom(fixed_type)*`
    pub(super) fn annot(&mut self) -> ParseResult<Annotation<'ast>> {
        self.parse_annots(|p| p.annot_atom(Self::fixed_type))
    }

    /// `let_annot = let_annot_atom(fixed_type)*`
    pub(super) fn let_annot(&mut self) -> ParseResult<LetMetadata<'ast>> {
        self.parse_annots(|p| p.let_annot_atom(Self::fixed_type))
    }

    /// `field_annot(typ) = field_annot_atom(typ)*`
    pub(super) fn field_annot(
        &mut self,
        typ: TypeRule<'ast, Self>,
    ) -> ParseResult<FieldMetadata<'ast>> {
        self.parse_annots(|p| p.field_annot_atom(typ))
    }

    /// ```text
    /// annot_atom(typ) = ":" typ
    ///                 | "|" typ
    /// ```
    fn annot_atom(&mut self, typ: TypeRule<'ast, Self>) -> ParseResult<Annotation<'ast>> {
        let mut annotation = Annotation::default();

        match self.peek() {
            T![:] => {
                self.bump(T![:]);
                annotation.typ = Some(typ(self)?);
            }
            T![|] => {
                self.bump(T![|]);
                annotation.contracts = self.alloc.alloc_singleton(typ(self)?);
            }
            _ => self.unreachable_token(),
        }

        Ok(annotation)
    }

    /// ```text
    /// let_annot_atom(typ) = "|" "doc" static_string
    ///                     | annot_atom(typ)
    /// ```
    fn let_annot_atom(&mut self, typ: TypeRule<'ast, Self>) -> ParseResult<LetMetadata<'ast>> {
        let mut metadata = LetMetadata::default();

        if self.eat_metadata(T![doc]).is_some() {
            let doc = self.static_string()?;
            metadata.doc = Some(self.alloc.alloc_str(&doc));
        } else {
            metadata.annotation = self.annot_atom(typ)?;
        }

        Ok(metadata)
    }

    /// Consume `"|" keyword` if it's what comes next, where `keyword` is one of `keywords`, and
    /// return the keyword. Otherwise, do nothing and return `None`.
    ///
    /// Error messages only list `|` as expected, not the keywords.
    fn eat_metadata(&mut self, keywords: impl Into<TokenSet>) -> Option<TokenKind> {
        if !self.at(T![|]) || !self.nth_at(1, keywords) {
            return None;
        }

        self.bump(T![|]);
        let keyword = self.peek();
        self.bump(keyword);
        Some(keyword)
    }

    /// ```text
    /// field_annot_atom(typ) = "|" "default"
    ///                       | "|" "force"
    ///                       | "|" "priority" signed_number
    ///                       | "|" "optional"
    ///                       | "|" "not_exported"
    ///                       | let_annot_atom(typ)
    /// ```
    fn field_annot_atom(&mut self, typ: TypeRule<'ast, Self>) -> ParseResult<FieldMetadata<'ast>> {
        let mut metadata = FieldMetadata::default();

        match self.eat_metadata(FIELD_METADATA) {
            Some(T![default]) => metadata.priority = MergePriority::Bottom,
            Some(T![force]) => metadata.priority = MergePriority::Top,
            Some(T![priority]) => {
                metadata.priority = MergePriority::Numeral(self.signed_number()?);
            }
            Some(T![optional]) => metadata.opt = true,
            Some(T![not_exported]) => metadata.not_exported = true,
            Some(_) => self.unreachable_token(),
            None => metadata = self.let_annot_atom(typ)?.into(),
        }

        Ok(metadata)
    }

    /// Parse any number of annotations with `atom`, and combine them.
    fn parse_annots<M: CombineAlloc<'ast> + Default>(
        &mut self,
        mut atom: impl FnMut(&mut Self) -> ParseResult<M>,
    ) -> ParseResult<M> {
        let mut result = M::default();
        while self.at(ANNOT_START) {
            result = M::combine(self.alloc, result, atom(self)?);
        }
        Ok(result)
    }
}
