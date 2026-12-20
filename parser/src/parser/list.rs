//! Comma-separated lists that may be empty. The bindings of a `let`, which can't, are parsed by
//! `Parser::let_bindings`.

use std::convert::Infallible;

use super::{
    ParseResult, Parser,
    token::{T, TokenKind, TokenSet},
};

/// Spec for how to parse a list of the grammar, such as elements of an array, branches of
/// a `match`, etc.
#[derive(Clone, Copy)]
pub(super) struct ListSpec {
    /// Which tokens end the list.
    ends: TokenSet,
    /// Whether parsing the list continues after an error. If so, a broken item is reported and
    /// dropped, and an unexpected token after an item is reported and skipped, up to the next
    /// comma. Otherwise, a broken item makes the whole list fail, and an unexpected token ends the
    /// list.
    recovers: bool,
}

#[rustfmt::skip]
impl ListSpec {
    pub(super) const MATCH_BRANCHES: ListSpec = ListSpec::recovering(&[T!['}']]);
    pub(super) const ARRAY_ELEMENTS: ListSpec = ListSpec::recovering(&[T![']']]);
    pub(super) const ENUM_ROWS: ListSpec = ListSpec::recovering(&[T!["|]"], T![;]]);
    pub(super) const RECORD_FIELDS: ListSpec = ListSpec::recovering(&[T!['}'], T![;]]);
    pub(super) const INCLUDES: ListSpec = ListSpec::strict(&[T![']']]);
    pub(super) const RECORD_PATTERN_FIELDS: ListSpec = ListSpec::strict(&[T!['}']]);
    pub(super) const ARRAY_PATTERN_ELEMENTS: ListSpec = ListSpec::strict(&[T![']']]);

    /// The specification of a list that continues after an error.
    const fn recovering(ends: &[TokenKind]) -> ListSpec {
        ListSpec { ends: TokenSet::new(ends), recovers: true }
    }

    /// The specification of a list that fails if one of its items does.
    const fn strict(ends: &[TokenKind]) -> ListSpec {
        ListSpec { ends: TokenSet::new(ends), recovers: false }
    }
}

impl Parser<'_, '_, '_> {
    /// Parse `item,*`, with an optional trailing comma, and return the items.
    ///
    /// The token after the list isn't consumed. After an error, it may not be one that can end the
    /// list: the caller must check it, which [Self::delimited] does.
    pub(super) fn parse_list<T>(
        &mut self,
        spec: ListSpec,
        item: impl FnMut(&mut Self) -> ParseResult<T>,
    ) -> ParseResult<Vec<T>> {
        let (items, _) = self.parse_list_with_tail(spec, item, |_| Ok(None::<Infallible>))?;
        Ok(items)
    }

    /// Parse `(item ",")* (item | tail)?`, and return the items and the tail. This is
    /// [Self::parse_list] for lists that may end with a special element, such as the `..` of a
    /// record pattern. No comma is allowed after the tail.
    ///
    /// `tail` is called wherever an item may start. It must return `None`, without consuming
    /// anything, if the tail isn't there.
    pub(super) fn parse_list_with_tail<T, U>(
        &mut self,
        spec: ListSpec,
        mut item: impl FnMut(&mut Self) -> ParseResult<T>,
        mut tail: impl FnMut(&mut Self) -> ParseResult<Option<U>>,
    ) -> ParseResult<(Vec<T>, Option<U>)> {
        let mut items = Vec::new();

        while !self.at(spec.ends) {
            if let Some(tail) = tail(self)? {
                return Ok((items, Some(tail)));
            }

            if spec.recovers {
                if let Ok(item) = self.recovering(&mut item) {
                    items.push(item);
                }

                if !self.list_separator(spec.ends) {
                    break;
                }
            } else {
                items.push(item(self)?);

                if !self.eat(T![,]) {
                    break;
                }
            }
        }

        Ok((items, None))
    }

    // test_err recover_list_separator
    // [1, 2 ; 3, 4]

    /// Consume the comma after an item, and return whether there was one. If the current token is
    /// neither a comma nor in `ends`, report it and skip to the next comma. If the enclosing
    /// construct ends before that, stop there and return `false` (see [Self::synchronize]).
    fn list_separator(&mut self, ends: TokenSet) -> bool {
        if self.eat(T![,]) {
            return true;
        }
        if self.at(ends) {
            return false;
        }
        self.report_unexpected();
        self.synchronize();
        self.eat(T![,])
    }
}
