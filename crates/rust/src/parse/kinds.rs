//! The kinds of node in a Rust tree.

/// Kinds the extractor tells apart; everything else that holds something is `Other`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Kind {
    Other,
    SourceFile,
    // Names and paths.
    Identifier,
    TypeIdentifier,
    PrimitiveType,
    FieldIdentifier,
    /// The `x` of the pattern `S { x }`.
    ShorthandField,
    SelfValue,
    Super,
    Crate,
    Lifetime,
    ScopedIdentifier,
    ScopedTypeIdentifier,
    // Items.
    Attribute,
    /// `#[..]`, holding an `Attribute`.
    AttributeItem,
    InnerAttributeItem,
    Visibility,
    Modifiers,
    Function,
    /// A function without a body.
    FunctionSignature,
    Struct,
    Union,
    Enum,
    EnumVariant,
    /// `{ a: A }`.
    FieldList,
    FieldDeclaration,
    Trait,
    Impl,
    DeclarationList,
    Module,
    Const,
    Static,
    TypeAlias,
    MacroDefinition,
    ExternCrate,
    Use,
    UseAs,
    UseList,
    ScopedUseList,
    UseWildcard,
    Parameter,
    SelfParameter,
    // Types.
    GenericType,
    Reference,
    Pointer,
    /// `dyn X` and `impl X`.
    TraitObject,
    /// `A + B`.
    Bounded,
    /// `Item = T` among type arguments.
    TypeBinding,
    // Statements.
    Block,
    Let,
    ExpressionStatement,
    EmptyStatement,
    // Expressions.
    Str,
    RawStr,
    Integer,
    Boolean,
    /// Other literals.
    Literal,
    Unit,
    Array,
    Tuple,
    Parenthesized,
    ReferenceExpression,
    Binary,
    Assign,
    /// `+=` and the like.
    Update,
    /// `<`, `<=`, `>` or `>=`.
    Comparison,
    /// `==` or `!=`.
    Equality,
    Cast,
    Call,
    Arguments,
    /// `f::<T>`.
    GenericFunction,
    MacroCall,
    FieldExpression,
    Index,
    Try,
    Await,
    StructExpression,
    FieldInitializer,
    ShorthandInitializer,
    BaseInitializer,
    Closure,
    Return,
    If,
    Match,
    For,
    /// `while` and `loop`.
    Loop,
    LetCondition,
    MatchArm,
    UnsafeBlock,
    // Patterns.
    MatchPattern,
    OrPattern,
    TupleStructPattern,
    StructPattern,
    FieldPattern,
    MutPattern,
    RefPattern,
    CapturedPattern,
}

impl Kind {
    /// Whether a node of this kind at the end of a block is a statement, not the block's value.
    pub fn stands(self) -> bool {
        self.item()
            || matches!(
                self,
                Kind::Let | Kind::ExpressionStatement | Kind::EmptyStatement | Kind::AttributeItem
            )
    }

    /// Whether it is an item.
    fn item(self) -> bool {
        matches!(
            self,
            Kind::Function
                | Kind::FunctionSignature
                | Kind::Struct
                | Kind::Union
                | Kind::Enum
                | Kind::Trait
                | Kind::Impl
                | Kind::Module
                | Kind::Const
                | Kind::Static
                | Kind::TypeAlias
                | Kind::MacroDefinition
                | Kind::ExternCrate
                | Kind::Use
        )
    }
}
