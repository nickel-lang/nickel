//! Patterns.
//!
//! Where a pattern may appear, and what it's followed by, restricts its syntax, so that parsing is
//! never ambiguous.
//!
//! # Parentheses
//!
//! ## Enum variants
//!
//! Functions can match on several arguments using a sequence of patterns, as in `fun {x} {y} z =>
//! x + y + z`. An enum variant pattern has the form `'Tag argument`. Thus `fun 'Foo 'Bar => ...`
//! could match on one argument, the variant `'Foo 'Bar`, or on two arguments that are bare enum
//! tags.
//!
//! To avoid the ambiguity, a variant must be parenthesized as a function argument: `fun 'Foo 'Bar`
//! is always a function of two arguments, and the other interpretation is written `fun ('Foo
//! 'Bar)`. The argument of a variant has the same restriction, because `'Foo ('Bar 5)` is more
//! readable than `'Foo 'Bar 5`. What can be used in those places without parentheses is an
//! *atomic* pattern ([Parser::atomic_pattern]). Parentheses are also allowed where they aren't
//! required, but only around variants and or-patterns.
//!
//! ## Or-patterns
//!
//! The same ambiguity, and solution, extends to or-patterns. As `or` is a valid identifier, `fun x
//! or y => ...` could be a function of three arguments, or of one argument matching `(x or y)`
//! (which isn't a valid or-pattern, because its branches bind different variables, but checking
//! that isn't the job of the parser). It's always the former: as a function argument or as the
//! argument of a variant, an or-pattern must be parenthesized.
//!
//! Inside an or-pattern, nested or-patterns must be parenthesized as well: `x or y or z` is a flat
//! or-pattern with three branches.
//!
//! # `or` as an identifier
//!
//! As `or` is a valid identifier, it's also a valid argument for a variant. After `'Foo or`, we
//! need to know if `or` is the argument of `'Foo`, or separates the branch `'Foo` from the next
//! one. It's a separator if what follows can start a pattern ([Parser::at_or_separator]), as no
//! pattern can be directly followed by another one, except as function arguments, where neither
//! variants nor or-patterns can appear without parentheses. Hence:
//!
//! - `'Foo or 'Bar` is an or-pattern with two branches.
//! - `'Foo or` is the variant `'Foo` applied to `or`.
//! - `'Foo or or` is an or-pattern, whose second branch is the variable `or`.
//!
//! After anything other than a bare enum tag, `or` can only be a separator.
//!
//! The other contextual keywords, `as` and `include`, can't be the argument of an unparenthesized
//! variant, nor can `or` if it's after an alias, as in `'Foo x @ or`. They can be aliases
//! themselves: `'Foo as @ x`.
//!
//! # Aliases
//!
//! In `x @ 'Foo or 'Bar`, the alias applies to the whole or-pattern. Only the last branch of an
//! or-pattern can have its own alias, as in `'Foo or x @ 'Bar`.

use super::{
    ParseResult, Parser,
    list::ListSpec,
    token::{
        BOOLEAN, CONSTANT_PATTERN_START, ENUM_ARG_START, ENUM_TAG_START, IDENT, PATTERN_START, T,
    },
};

use crate::{
    ast::pattern::{
        ArrayPattern, ConstantPattern, ConstantPatternData, EnumPattern, FieldPattern, OrPattern,
        Pattern, PatternData, RecordPattern, TailPattern,
    },
    identifier::LocIdent,
};

impl<'ast> Parser<'_, 'ast, '_> {
    /// `pattern = alias? or_pattern`
    ///
    /// A pattern in a let-binding, a match branch, or inside another pattern.
    pub(super) fn pattern(&mut self) -> ParseResult<Pattern<'ast>> {
        self.aliased(Self::or_pattern)
    }

    /// `pattern_fun = alias? atomic_pattern`
    ///
    /// A function argument.
    pub(super) fn pattern_fun(&mut self) -> ParseResult<Pattern<'ast>> {
        self.aliased(Self::atomic_pattern)
    }

    /// Parse `alias? f`. The position of the pattern includes the alias.
    fn aliased(
        &mut self,
        f: impl FnOnce(&mut Self) -> ParseResult<PatternData<'ast>>,
    ) -> ParseResult<Pattern<'ast>> {
        let start = self.start();
        let alias = if self.at_alias() {
            Some(self.alias()?)
        } else {
            None
        };
        let data = f(self)?;

        Ok(Pattern {
            alias,
            data,
            pos: self.pos_from(start),
        })
    }

    /// `alias = ident "@"`
    fn alias(&mut self) -> ParseResult<LocIdent> {
        let alias = self.ident()?;
        self.bump(T![@]);
        Ok(alias)
    }

    /// Whether the input starts with an alias.
    fn at_alias(&mut self) -> bool {
        self.at(IDENT) && self.nth_at(1, T![@])
    }

    // ---------------------------------------------------------------------------------------
    // Or-patterns and enum variants
    // ---------------------------------------------------------------------------------------

    /// ```text
    /// or_pattern = or_branch
    ///            | or_branch or_branches
    /// ```
    fn or_pattern(&mut self) -> ParseResult<PatternData<'ast>> {
        let start = self.start();
        let first = self.or_branch()?;
        if self.at(T![or]) {
            self.or_branches(first, start)
        } else {
            Ok(first)
        }
    }

    // test_err recover_or_after_alias
    // match { x or y @ 'A or z => 1, 'B => 2 }

    /// `or_branches = ("or" or_branch)* ("or" alias? or_branch)`
    ///
    /// Returns the whole or-pattern, whose first branch is `first` and started at `start`.
    fn or_branches(
        &mut self,
        first: PatternData<'ast>,
        start: usize,
    ) -> ParseResult<PatternData<'ast>> {
        let mut patterns = vec![Pattern {
            data: first,
            alias: None,
            pos: self.pos_from(start),
        }];

        // Only the last branch can have an alias.
        while patterns.last().is_some_and(|last| last.alias.is_none()) && self.eat(T![or]) {
            patterns.push(self.aliased(Self::or_branch)?);
        }

        Ok(PatternData::Or(self.alloc.alloc(OrPattern {
            patterns: self.alloc.alloc_many(patterns),
            pos: self.pos_from(start),
        })))
    }

    /// ```text
    /// or_branch = enum_tag enum_arg?
    ///           | atomic_pattern
    /// ```
    fn or_branch(&mut self) -> ParseResult<PatternData<'ast>> {
        if !self.at(ENUM_TAG_START) {
            return self.atomic_pattern();
        }

        let start = self.start();
        let tag = self.enum_tag()?;
        let pattern = self.enum_arg()?;

        Ok(PatternData::Enum(self.alloc.alloc(EnumPattern {
            tag,
            pattern,
            pos: self.pos_from(start),
        })))
    }

    /// ```text
    /// enum_arg = alias? atomic_pattern
    ///          | "or"
    /// ```
    ///
    /// The argument of an enum variant, if present. In the first alternative, the atomic pattern
    /// can't be `or`, `as` nor `include`.
    fn enum_arg(&mut self) -> ParseResult<Option<Pattern<'ast>>> {
        if self.at_or_separator() {
            Ok(None)
        } else if self.at(ENUM_ARG_START) || self.at_alias() {
            let arg = self.aliased(|p| {
                if p.at(ENUM_ARG_START) {
                    p.atomic_pattern()
                } else {
                    Err(p.unexpected())
                }
            })?;
            Ok(Some(arg))
        } else if self.at(T![or]) {
            Ok(Some(Pattern::any(self.ident()?)))
        } else {
            Ok(None)
        }
    }

    /// Whether the input starts with an `or` that separates two branches, rather than being an
    /// identifier (see the module documentation).
    fn at_or_separator(&mut self) -> bool {
        self.nth_at(0, T![or]) && self.nth_at(1, PATTERN_START)
    }

    // ---------------------------------------------------------------------------------------
    // Atomic patterns
    // ---------------------------------------------------------------------------------------

    /// ```text
    /// atomic_pattern = ident
    ///                | enum_tag
    ///                | record_pattern
    ///                | array_pattern
    ///                | constant_pattern
    ///                | "_"
    ///                | parenthesized_pattern
    /// ```
    ///
    /// A pattern that can be used anywhere without parentheses (see the module documentation).
    fn atomic_pattern(&mut self) -> ParseResult<PatternData<'ast>> {
        Ok(match self.peek() {
            kind if IDENT.contains(kind) => PatternData::Any(self.ident()?),
            kind if ENUM_TAG_START.contains(kind) => {
                let (tag, pos) = self.spanned(Self::enum_tag)?;
                PatternData::Enum(self.alloc.alloc(EnumPattern {
                    tag,
                    pattern: None,
                    pos,
                }))
            }
            T!['{'] => PatternData::Record(self.alloc.alloc(self.record_pattern()?)),
            T!['['] => PatternData::Array(self.alloc.alloc(self.array_pattern()?)),
            kind if CONSTANT_PATTERN_START.contains(kind) => {
                PatternData::Constant(self.alloc.alloc(self.constant_pattern()?))
            }
            T![_] => {
                self.bump(T![_]);
                PatternData::Wildcard
            }
            T!['('] => self.parenthesized_pattern()?,
            kind => {
                debug_assert!(!PATTERN_START.contains(kind), "unhandled pattern: {kind:?}");
                self.expecting(PATTERN_START);
                return Err(self.unexpected());
            }
        })
    }

    /// `parenthesized_pattern = "(" or_pattern ")"`
    ///
    /// Parentheses are only allowed around patterns that need them: or-patterns with several
    /// branches, and enum variants that aren't already parenthesized.
    fn parenthesized_pattern(&mut self) -> ParseResult<PatternData<'ast>> {
        self.delimited(T!['('], T![')'], |p| {
            let is_parenthesized = p.nth_at(0, T!['(']);
            let start = p.start();
            let first = p.or_branch()?;

            if p.at(T![or]) {
                return p.or_branches(first, start);
            }

            match &first {
                PatternData::Enum(variant) if variant.pattern.is_some() && !is_parenthesized => {
                    Ok(first)
                }
                _ => Err(p.unexpected()),
            }
        })
    }

    /// ```text
    /// constant_pattern = boolean
    ///                  | "null"
    ///                  | standard_static_string
    ///                  | signed_number
    /// ```
    fn constant_pattern(&mut self) -> ParseResult<ConstantPattern<'ast>> {
        let start = self.start();

        let data = match self.peek() {
            kind if BOOLEAN.contains(kind) => ConstantPatternData::Bool(self.boolean()),
            T![null] => {
                self.bump(T![null]);
                ConstantPatternData::Null
            }
            T!['"'] => {
                let s = self.standard_static_string()?;
                ConstantPatternData::String(self.alloc.alloc_str(&s))
            }
            _ => {
                let n = self.signed_number()?;
                ConstantPatternData::Number(self.alloc.alloc_number(n))
            }
        };

        Ok(ConstantPattern {
            data,
            pos: self.pos_from(start),
        })
    }

    /// `record_pattern = "{" (field_pattern ",")* (field_pattern | ellipsis)? "}"`
    fn record_pattern(&mut self) -> ParseResult<RecordPattern<'ast>> {
        let start = self.start();
        let (patterns, tail) = self.delimited(T!['{'], T!['}'], |p| {
            p.parse_list_with_tail(
                ListSpec::RECORD_PATTERN_FIELDS,
                Self::field_pattern,
                Self::ellipsis,
            )
        })?;

        let pattern = RecordPattern {
            patterns: self.alloc.alloc_many(patterns),
            tail: tail.unwrap_or(TailPattern::Empty),
            pos: self.pos_from(start),
        };

        if let Err(error) = pattern.check_dup() {
            self.report_semantic(error);
        }
        Ok(pattern)
    }

    /// `ellipsis = ".." ident?`, if present.
    fn ellipsis(&mut self) -> ParseResult<Option<TailPattern>> {
        if !self.eat(T![..]) {
            return Ok(None);
        }

        if self.at(IDENT) {
            Ok(Some(TailPattern::Capture(self.ident()?)))
        } else {
            Ok(Some(TailPattern::Open))
        }
    }

    /// `field_pattern = ident annot ("?" term)? ("=" pattern)?`
    fn field_pattern(&mut self) -> ParseResult<FieldPattern<'ast>> {
        let start = self.start();
        let matched_id = self.ident()?;
        let annotation = self.annot()?;
        let default = self.after(T![?], |p| Ok(p.term()))?;

        let pattern = if self.eat(T![=]) {
            self.pattern()?
        } else {
            Pattern::any(matched_id)
        };

        Ok(FieldPattern {
            matched_id,
            annotation,
            default,
            pattern,
            pos: self.pos_from(start),
        })
    }

    /// `array_pattern = "[" (pattern ",")* (pattern | ellipsis)? "]"`
    fn array_pattern(&mut self) -> ParseResult<ArrayPattern<'ast>> {
        let start = self.start();
        let (patterns, tail) = self.delimited(T!['['], T![']'], |p| {
            p.parse_list_with_tail(
                ListSpec::ARRAY_PATTERN_ELEMENTS,
                Self::pattern,
                Self::ellipsis,
            )
        })?;

        Ok(ArrayPattern {
            patterns: self.alloc.alloc_many(patterns),
            tail: tail.unwrap_or(TailPattern::Empty),
            pos: self.pos_from(start),
        })
    }
}
