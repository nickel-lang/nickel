//! The table of primitive operators.

use crate::{
    ast::{RecordOpKind, primop::PrimOp},
    lexer::NormalToken,
};

/// A description of the syntax of a primop.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum PrimOpSyntax {
    /// `"%op%" atom{n}`: an operator, with its arity `n`.
    Prefix(PrimOp, usize),
    /// `"%enum/embed%" ident atom`
    EnumEmbed,
    /// `"%op%"`: an operator of any arity, which needs a feature of this crate that is disabled.
    #[cfg_attr(feature = "nix-experimental", allow(dead_code))]
    Disabled { feature: &'static str },
}

/// Return the syntax of a primitive operator token, or `None` if the token isn't a primitive
/// operator (or is a reserved one which isn't available in the surface syntax).
pub(super) fn primop_syntax(token: &NormalToken<'_>) -> Option<PrimOpSyntax> {
    use RecordOpKind::{ConsiderAllFields, IgnoreEmptyOpt};

    let nary = |op, arity| Some(PrimOpSyntax::Prefix(op, arity));
    let unary = |op| nary(op, 1);
    let binary = |op| nary(op, 2);

    match token {
        // Unary operators
        NormalToken::Typeof => unary(PrimOp::Typeof),
        NormalToken::Cast => unary(PrimOp::Cast),
        NormalToken::Blame => unary(PrimOp::Blame),
        NormalToken::LabelFlipPol => unary(PrimOp::LabelFlipPol),
        NormalToken::LabelPol => unary(PrimOp::LabelPol),
        NormalToken::LabelGoDom => unary(PrimOp::LabelGoDom),
        NormalToken::LabelGoCodom => unary(PrimOp::LabelGoCodom),
        NormalToken::LabelGoArray => unary(PrimOp::LabelGoArray),
        NormalToken::LabelGoDict => unary(PrimOp::LabelGoDict),
        NormalToken::EnumEmbed => Some(PrimOpSyntax::EnumEmbed),
        NormalToken::ArrayMap => unary(PrimOp::ArrayMap),
        NormalToken::ArrayGen => unary(PrimOp::ArrayGen),
        NormalToken::RecordMap => unary(PrimOp::RecordMap),
        NormalToken::Seq => unary(PrimOp::Seq),
        NormalToken::DeepSeq => unary(PrimOp::DeepSeq),
        NormalToken::OpForce => unary(PrimOp::Force {
            ignore_not_exported: false,
        }),
        NormalToken::ArrayLength => unary(PrimOp::ArrayLength),
        NormalToken::RecordFields => unary(PrimOp::RecordFields(IgnoreEmptyOpt)),
        NormalToken::RecordFieldsWithOpts => unary(PrimOp::RecordFields(ConsiderAllFields)),
        NormalToken::RecordValues => unary(PrimOp::RecordValues),
        NormalToken::StringTrim => unary(PrimOp::StringTrim),
        NormalToken::StringChars => unary(PrimOp::StringChars),
        NormalToken::StringUppercase => unary(PrimOp::StringUppercase),
        NormalToken::StringLowercase => unary(PrimOp::StringLowercase),
        NormalToken::StringLength => unary(PrimOp::StringLength),
        NormalToken::ToString => unary(PrimOp::ToString),
        NormalToken::DebugString => unary(PrimOp::DebugString),
        NormalToken::NumberFromString => unary(PrimOp::NumberFromString),
        NormalToken::EnumFromString => unary(PrimOp::EnumFromString),
        NormalToken::StringIsMatch => unary(PrimOp::StringIsMatch),
        NormalToken::StringFind => unary(PrimOp::StringFind),
        NormalToken::StringFindAll => unary(PrimOp::StringFindAll),
        NormalToken::RecordEmptyWithTail => unary(PrimOp::RecordEmptyWithTail),
        NormalToken::RecordFreeze => unary(PrimOp::RecordFreeze),
        NormalToken::Trace => unary(PrimOp::Trace),
        NormalToken::LabelPushDiag => unary(PrimOp::LabelPushDiag),
        #[cfg(feature = "nix-experimental")]
        NormalToken::EvalNix => unary(PrimOp::EvalNix),
        #[cfg(not(feature = "nix-experimental"))]
        NormalToken::EvalNix => Some(PrimOpSyntax::Disabled {
            feature: "nix-experimental",
        }),
        NormalToken::EnumGetArg => unary(PrimOp::EnumGetArg),
        NormalToken::EnumMakeVariant => unary(PrimOp::EnumMakeVariant),
        NormalToken::EnumIsVariant => unary(PrimOp::EnumIsVariant),
        NormalToken::EnumGetTag => unary(PrimOp::EnumGetTag),
        NormalToken::ContractCustom => unary(PrimOp::ContractCustom),
        NormalToken::NumberArcCos => unary(PrimOp::NumberArcCos),
        NormalToken::NumberArcSin => unary(PrimOp::NumberArcSin),
        NormalToken::NumberArcTan => unary(PrimOp::NumberArcTan),
        NormalToken::NumberCos => unary(PrimOp::NumberCos),
        NormalToken::NumberSin => unary(PrimOp::NumberSin),
        NormalToken::NumberTan => unary(PrimOp::NumberTan),

        // Binary operators
        NormalToken::ContractApply => binary(PrimOp::ContractApply),
        NormalToken::ContractCheck => binary(PrimOp::ContractCheck),
        NormalToken::ContractArrayLazyApp => binary(PrimOp::ContractArrayLazyApp),
        NormalToken::ContractRecordLazyApp => binary(PrimOp::ContractRecordLazyApp),
        NormalToken::Seal => binary(PrimOp::Seal),
        NormalToken::Unseal => binary(PrimOp::Unseal),
        NormalToken::LabelGoField => binary(PrimOp::LabelGoField),
        NormalToken::RecordHasField => binary(PrimOp::RecordHasField(IgnoreEmptyOpt)),
        NormalToken::RecordHasFieldWithOpts => binary(PrimOp::RecordHasField(ConsiderAllFields)),
        NormalToken::RecordFieldIsDefined => binary(PrimOp::RecordFieldIsDefined(IgnoreEmptyOpt)),
        NormalToken::RecordFieldIsDefinedWithOpts => {
            binary(PrimOp::RecordFieldIsDefined(ConsiderAllFields))
        }
        NormalToken::ArrayAt => binary(PrimOp::ArrayAt),
        NormalToken::OpHash => binary(PrimOp::Hash),
        NormalToken::Serialize => binary(PrimOp::Serialize),
        NormalToken::Deserialize => binary(PrimOp::Deserialize),
        NormalToken::NumberArcTan2 => binary(PrimOp::NumberArcTan2),
        NormalToken::NumberLog => binary(PrimOp::NumberLog),
        NormalToken::Pow => binary(PrimOp::Pow),
        NormalToken::StringSplit => binary(PrimOp::StringSplit),
        NormalToken::StringContains => binary(PrimOp::StringContains),
        NormalToken::StringCompare => binary(PrimOp::StringCompare),
        NormalToken::StringBase64Encode => binary(PrimOp::StringBase64Encode),
        NormalToken::StringBase64Decode => binary(PrimOp::StringBase64Decode),
        NormalToken::RecordInsert => binary(PrimOp::RecordInsert(IgnoreEmptyOpt)),
        NormalToken::RecordInsertWithOpts => binary(PrimOp::RecordInsert(ConsiderAllFields)),
        NormalToken::RecordRemove => binary(PrimOp::RecordRemove(IgnoreEmptyOpt)),
        NormalToken::RecordRemoveWithOpts => binary(PrimOp::RecordRemove(ConsiderAllFields)),
        NormalToken::RecordSplitPair => binary(PrimOp::RecordSplitPair),
        NormalToken::RecordDisjointMerge => binary(PrimOp::RecordDisjointMerge),
        NormalToken::LabelWithMessage => binary(PrimOp::LabelWithMessage),
        NormalToken::LabelWithNotes => binary(PrimOp::LabelWithNotes),
        NormalToken::LabelAppendNote => binary(PrimOp::LabelAppendNote),
        NormalToken::LabelLookupTypeVar => binary(PrimOp::LabelLookupTypeVar),

        // N-ary operators
        NormalToken::StringReplace => nary(PrimOp::StringReplace, 3),
        NormalToken::StringReplaceRegex => nary(PrimOp::StringReplaceRegex, 3),
        NormalToken::StringSubstr => nary(PrimOp::StringSubstr, 3),
        NormalToken::RecordSealTail => nary(PrimOp::RecordSealTail, 4),
        NormalToken::RecordUnsealTail => nary(PrimOp::RecordUnsealTail, 3),
        NormalToken::LabelInsertTypeVar => nary(PrimOp::LabelInsertTypeVar, 3),
        NormalToken::ArraySlice => nary(PrimOp::ArraySlice, 3),
        NormalToken::RecordMergeContract => nary(PrimOp::MergeContract, 3),

        // Recursive priorities are disabled since 1.2.0: `%rec_force%` and `%rec_default%` are
        // lexed but not part of the grammar.
        NormalToken::OpRecForce | NormalToken::OpRecDefault => None,

        // The other tokens are listed, rather than matched by a wildcard, so that the compiler
        // points here when a primitive operator is added to the lexer.
        #[rustfmt::skip]
        NormalToken::Error | NormalToken::Identifier(_) | NormalToken::DecNumLiteral(_) |
        NormalToken::HexNumLiteral(_) | NormalToken::OctNumLiteral(_) |
        NormalToken::BinNumLiteral(_) | NormalToken::RawEnumTag(_) |
        NormalToken::StrEnumTagBegin | NormalToken::Dyn | NormalToken::Number |
        NormalToken::Bool | NormalToken::String | NormalToken::Array | NormalToken::If |
        NormalToken::Then | NormalToken::Else | NormalToken::Forall | NormalToken::In |
        NormalToken::Let | NormalToken::Rec | NormalToken::Match | NormalToken::Null |
        NormalToken::True | NormalToken::False | NormalToken::Or | NormalToken::As |
        NormalToken::Include | NormalToken::QuestionMark | NormalToken::Comma |
        NormalToken::Semicolon | NormalToken::Colon | NormalToken::Dollar | NormalToken::Equals |
        NormalToken::NotEquals | NormalToken::Ampersand | NormalToken::Dot |
        NormalToken::DoubleQuote | NormalToken::Plus | NormalToken::Minus | NormalToken::Times |
        NormalToken::Div | NormalToken::Percent | NormalToken::DoublePlus |
        NormalToken::DoubleEq | NormalToken::At | NormalToken::DoubleAnd |
        NormalToken::DoublePipe | NormalToken::Bang | NormalToken::Ellipsis | NormalToken::Fun |
        NormalToken::Import | NormalToken::Pipe | NormalToken::RightPipe |
        NormalToken::SimpleArrow | NormalToken::DoubleArrow | NormalToken::Underscore |
        NormalToken::MultiStringStart(_) | NormalToken::SymbolicStringStart(_) |
        NormalToken::Default | NormalToken::Doc | NormalToken::Optional | NormalToken::Priority |
        NormalToken::Force | NormalToken::NotExported | NormalToken::LBrace |
        NormalToken::RBrace | NormalToken::LBracket | NormalToken::RBracket |
        NormalToken::LParen | NormalToken::RParen | NormalToken::LAngleBracket |
        NormalToken::LessOrEq | NormalToken::RAngleBracket | NormalToken::GreaterOrEq |
        NormalToken::EnumOpen | NormalToken::EnumClose | NormalToken::LineComment => None,
    }
}
