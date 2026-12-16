use crate::rust::RustGenerator;
use forgedb_parser::{FieldType, Schema};
use proc_macro2::{Ident, Literal, TokenStream};
use quote::{format_ident, quote};

pub(crate) const MAX_ONE_BYTE_NULLABLE_ENUM_VARIANTS: usize = 255;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Shape {
    U32,
    I32,
    U64,
    I64,
    F64,
    Bool,
    Uuid,
    Timestamp,
    Decimal,
    Bytes(usize),
    Enum { name: String, variants: usize },
    Array(Box<Shape>, usize),
    Struct(String),
    Nullable(Box<Shape>),
}

#[derive(Clone)]
pub(crate) struct Offset {
    base: Option<TokenStream>,
    lit: usize,
}

impl Offset {
    pub(crate) fn zero() -> Self {
        Offset { base: None, lit: 0 }
    }

    fn element(&self, index: &Ident, width: usize) -> Self {
        let width = Literal::usize_unsuffixed(width);
        let scaled = quote! { #index * #width };
        let base = if self.base.is_none() && self.lit == 0 {
            scaled
        } else {
            let start = self.tokens();
            quote! { #start + #scaled }
        };
        Offset {
            base: Some(base),
            lit: 0,
        }
    }

    fn plus(&self, n: usize) -> Self {
        Offset {
            base: self.base.clone(),
            lit: self.lit + n,
        }
    }

    fn tokens(&self) -> TokenStream {
        let lit = Literal::usize_unsuffixed(self.lit);
        match &self.base {
            None => quote! { #lit },
            Some(base) if self.lit == 0 => quote! { #base },
            Some(base) => quote! { #base + #lit },
        }
    }

    fn end(&self, width: usize) -> TokenStream {
        self.plus(width).tokens()
    }
}

#[derive(Clone)]
pub(crate) struct DecodeCtx {
    pub(crate) model: TokenStream,
    pub(crate) field: TokenStream,
    pub(crate) row: TokenStream,
    pub(crate) member: Option<String>,
}

impl DecodeCtx {
    fn corrupt(&self, byte: &Ident) -> TokenStream {
        let model = &self.model;
        let row = &self.row;
        let field = &self.field;
        let path = match &self.member {
            Some(member) => quote! { &format!("{}.{}", #field, #member) },
            None => quote! { #field },
        };
        quote! { __forgedb_corrupt(#model, #path, #row, #byte) }
    }
}

fn one_byte_enum(variants: usize) -> bool {
    variants <= MAX_ONE_BYTE_NULLABLE_ENUM_VARIANTS
}

impl Shape {
    pub(crate) fn of(schema: &Schema, ty: &FieldType) -> Option<Shape> {
        Some(match RustGenerator::resolved_type(schema, ty) {
            FieldType::U32 => Shape::U32,
            FieldType::I32 => Shape::I32,
            FieldType::U64 => Shape::U64,
            FieldType::I64 => Shape::I64,
            FieldType::F64 => Shape::F64,
            FieldType::Bool => Shape::Bool,
            FieldType::Uuid => Shape::Uuid,
            FieldType::Timestamp(_) => Shape::Timestamp,
            FieldType::Decimal => Shape::Decimal,
            FieldType::Bytes(n) => Shape::Bytes(n),
            FieldType::Enum(name) => Self::named(schema, &name)?,
            FieldType::StructType(name) => Self::named(schema, &name)?,
            FieldType::OptionalStructType(name) => {
                Shape::Nullable(Box::new(Self::named(schema, &name)?))
            }
            FieldType::Nullable(inner) => Shape::Nullable(Box::new(Self::of(schema, &inner)?)),
            FieldType::FixedArray(inner, n) => Shape::Array(Box::new(Self::of(schema, &inner)?), n),
            FieldType::String
            | FieldType::StringN { .. }
            | FieldType::Json
            | FieldType::Relation(_)
            | FieldType::Component(_) => return None,
        })
    }

    fn named(schema: &Schema, name: &str) -> Option<Shape> {
        if let Some(def) = schema.find_enum(name) {
            return Some(Shape::Enum {
                name: name.to_string(),
                variants: def.variants.len(),
            });
        }
        schema.find_struct(name).map(|_| Shape::Struct(name.to_string()))
    }

    pub(crate) fn width(&self, schema: &Schema) -> usize {
        match self {
            Shape::U32 | Shape::I32 => 4,
            Shape::U64 | Shape::I64 | Shape::F64 | Shape::Timestamp => 8,
            Shape::Bool | Shape::Enum { .. } => 1,
            Shape::Uuid | Shape::Decimal => 16,
            Shape::Bytes(n) => *n,
            Shape::Array(inner, n) => inner.width(schema) * n,
            Shape::Struct(name) => struct_members(schema, name)
                .iter()
                .map(|(_, shape)| shape.width(schema))
                .sum(),
            Shape::Nullable(inner) => match &**inner {
                Shape::Bool => 1,
                Shape::Enum { variants, .. } if one_byte_enum(*variants) => 1,
                other => 1 + other.width(schema),
            },
        }
    }

    pub(crate) fn rust_type(&self) -> TokenStream {
        match self {
            Shape::U32 => quote! { u32 },
            Shape::I32 => quote! { i32 },
            Shape::U64 => quote! { u64 },
            Shape::I64 => quote! { i64 },
            Shape::F64 => quote! { f64 },
            Shape::Bool => quote! { bool },
            Shape::Uuid => quote! { Uuid },
            Shape::Timestamp => quote! { Timestamp },
            Shape::Decimal => quote! { rust_decimal::Decimal },
            Shape::Bytes(n) => quote! { [u8; #n] },
            Shape::Enum { name, .. } | Shape::Struct(name) => {
                let ident = format_ident!("{}", name);
                quote! { #ident }
            }
            Shape::Array(inner, n) => {
                let inner = inner.rust_type();
                quote! { [#inner; #n] }
            }
            Shape::Nullable(inner) => {
                let inner = inner.rust_type();
                quote! { Option<#inner> }
            }
        }
    }

    pub(crate) fn encode(
        &self,
        schema: &Schema,
        value: &TokenStream,
        buf: &Ident,
        off: &Offset,
        depth: usize,
    ) -> TokenStream {
        let o = off.tokens();
        let w = self.width(schema);
        let end = off.end(w);
        match self {
            Shape::U32 | Shape::I32 | Shape::U64 | Shape::I64 => quote! {
                #buf[#o..#end].copy_from_slice(&(*#value).to_le_bytes());
            },
            Shape::F64 => quote! {
                #buf[#o..#end].copy_from_slice(&(*#value).to_bits().to_le_bytes());
            },
            Shape::Timestamp => quote! {
                #buf[#o..#end].copy_from_slice(&i64::from(*#value).to_le_bytes());
            },
            Shape::Bool => quote! {
                #buf[#o] = u8::from(*#value);
            },
            Shape::Uuid => quote! {
                #buf[#o..#end].copy_from_slice((#value).as_bytes());
            },
            Shape::Decimal => quote! {
                #buf[#o..#end].copy_from_slice(&(#value).serialize());
            },
            Shape::Bytes(_) => quote! {
                #buf[#o..#end].copy_from_slice(&(#value)[..]);
            },
            Shape::Enum { .. } => quote! {
                #buf[#o] = (#value).__to_u8();
            },
            Shape::Struct(_) => quote! {
                (#value).__forgedb_encode(&mut #buf[#o..#end]);
            },
            Shape::Array(inner, _) => {
                let i = format_ident!("__fx_i{}", depth);
                let e = format_ident!("__fx_e{}", depth);
                let at = off.element(&i, inner.width(schema));
                let body = inner.encode(schema, &quote! { #e }, buf, &at, depth + 1);
                quote! {
                    for (#i, #e) in (#value).iter().enumerate() {
                        #body
                    }
                }
            }
            Shape::Nullable(inner) => match &**inner {
                Shape::Bool => quote! {
                    #buf[#o] = match #value {
                        None => 0b00u8,
                        Some(false) => 0b01u8,
                        Some(true) => 0b11u8,
                    };
                },
                Shape::Enum { variants, .. } if one_byte_enum(*variants) => {
                    let x = format_ident!("__fx_x{}", depth);
                    quote! {
                        #buf[#o] = match #value {
                            None => 0u8,
                            Some(#x) => #x.__to_u8() + 1,
                        };
                    }
                }
                other => {
                    let x = format_ident!("__fx_x{}", depth);
                    let body = other.encode(schema, &quote! { #x }, buf, &off.plus(1), depth + 1);
                    quote! {
                        if let Some(#x) = #value {
                            #buf[#o] = 1u8;
                            #body
                        }
                    }
                }
            },
        }
    }

    pub(crate) fn decode(
        &self,
        schema: &Schema,
        bytes: &Ident,
        off: &Offset,
        ctx: &DecodeCtx,
        depth: usize,
    ) -> TokenStream {
        let o = off.tokens();
        let w = self.width(schema);
        let wl = Literal::usize_unsuffixed(w);
        let end = off.end(w);
        let take = quote! { __forgedb_take::<#wl>(#bytes, #o) };
        let byte = format_ident!("__fx_b{}", depth);
        match self {
            Shape::U32 => quote! { u32::from_le_bytes(#take) },
            Shape::I32 => quote! { i32::from_le_bytes(#take) },
            Shape::U64 => quote! { u64::from_le_bytes(#take) },
            Shape::I64 => quote! { i64::from_le_bytes(#take) },
            Shape::F64 => quote! { f64::from_bits(u64::from_le_bytes(#take)) },
            Shape::Timestamp => quote! { Timestamp::from(i64::from_le_bytes(#take)) },
            Shape::Uuid => quote! { Uuid::from_bytes(#take) },
            Shape::Decimal => quote! { rust_decimal::Decimal::deserialize(#take) },
            Shape::Bytes(_) => take,
            Shape::Bool => {
                let corrupt = ctx.corrupt(&byte);
                quote! {
                    match #bytes[#o] {
                        0u8 => false,
                        1u8 => true,
                        #byte => #corrupt,
                    }
                }
            }
            Shape::Enum { name, .. } => {
                let ident = format_ident!("{}", name);
                let corrupt = ctx.corrupt(&byte);
                quote! {
                    match #ident::__try_from_u8(#bytes[#o]) {
                        Some(__fx_v) => __fx_v,
                        None => {
                            let #byte = #bytes[#o];
                            #corrupt
                        }
                    }
                }
            }
            Shape::Struct(name) => {
                let ident = format_ident!("{}", name);
                let model = &ctx.model;
                let field = &ctx.field;
                let row = &ctx.row;
                quote! {
                    #ident::__forgedb_decode(&#bytes[#o..#end], #model, #field, #row)
                }
            }
            Shape::Array(inner, n) => {
                let i = format_ident!("__fx_i{}", depth);
                let at = off.element(&i, inner.width(schema));
                let body = inner.decode(schema, bytes, &at, ctx, depth + 1);
                let ty = inner.rust_type();
                quote! {
                    std::array::from_fn::<#ty, #n, _>(|#i| #body)
                }
            }
            Shape::Nullable(inner) => {
                let corrupt = ctx.corrupt(&byte);
                match &**inner {
                    Shape::Bool => quote! {
                        match #bytes[#o] {
                            0b00u8 => None,
                            0b01u8 => Some(false),
                            0b11u8 => Some(true),
                            #byte => #corrupt,
                        }
                    },
                    Shape::Enum { name, variants } if one_byte_enum(*variants) => {
                        let ident = format_ident!("{}", name);
                        quote! {
                            match #bytes[#o] {
                                0u8 => None,
                                #byte => match #ident::__try_from_u8(#byte - 1) {
                                    Some(__fx_v) => Some(__fx_v),
                                    None => #corrupt,
                                },
                            }
                        }
                    }
                    other => {
                        let body = other.decode(schema, bytes, &off.plus(1), ctx, depth + 1);
                        quote! {
                            match #bytes[#o] {
                                0u8 => None,
                                1u8 => Some(#body),
                                #byte => #corrupt,
                            }
                        }
                    }
                }
            }
        }
    }
}

fn struct_members(schema: &Schema, name: &str) -> Vec<(String, Shape)> {
    schema
        .find_struct(name)
        .map(|def| {
            def.fields
                .iter()
                .map(|f| {
                    let shape = Shape::of(schema, &f.field_type).unwrap_or_else(|| {
                        panic!(
                            "struct member {name}.{} has no stated encoding; \
                             validate_fixed_shapes must refuse it before generation",
                            f.name
                        )
                    });
                    (f.name.clone(), shape)
                })
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn struct_impl(schema: &Schema, struct_def: &forgedb_parser::Struct) -> TokenStream {
    let ident = format_ident!("{}", struct_def.name);
    let shape = Shape::Struct(struct_def.name.clone());
    let width = Literal::usize_unsuffixed(shape.width(schema));
    let out = format_ident!("__out");
    let bytes = format_ident!("__b");

    let mut offset = 0usize;
    let mut encodes = Vec::new();
    let mut decodes = Vec::new();
    for (name, member) in struct_members(schema, &struct_def.name) {
        let fident = format_ident!("{}", name);
        let at = Offset::zero().plus(offset);
        encodes.push(member.encode(schema, &quote! { &self.#fident }, &out, &at, 0));
        let ctx = DecodeCtx {
            model: quote! { __model },
            field: quote! { __field },
            row: quote! { __row },
            member: Some(name.clone()),
        };
        let value = member.decode(schema, &bytes, &at, &ctx, 0);
        decodes.push(quote! { #fident: #value });
        offset += member.width(schema);
    }

    quote! {
        impl #ident {
            pub const __FORGEDB_WIDTH: usize = #width;

            fn __forgedb_encode(&self, __out: &mut [u8]) {
                #(#encodes)*
            }

            fn __forgedb_decode(__b: &[u8], __model: &str, __field: &str, __row: usize) -> Self {
                #ident {
                    #(#decodes,)*
                }
            }
        }
    }
}

pub(crate) fn module_helpers() -> TokenStream {
    quote! {
        fn __forgedb_take<const N: usize>(__b: &[u8], __at: usize) -> [u8; N] {
            let mut __a = [0u8; N];
            __a.copy_from_slice(&__b[__at..__at + N]);
            __a
        }

        #[cold]
        #[inline(never)]
        fn __forgedb_corrupt(__model: &str, __field: &str, __row: usize, __byte: u8) -> ! {
            panic!(
                "ForgeDB: {}.{} at row {} holds the byte {:#04x}, which is not a valid \
                 presence, bool or enum byte; the column file is corrupt",
                __model, __field, __row, __byte
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema(src: &str) -> Schema {
        forgedb_parser::Parser::new(src).unwrap().parse().unwrap()
    }

    fn field_width(schema: &Schema, model: &str, field: &str) -> usize {
        let ty = &schema
            .find_model(model)
            .unwrap()
            .fields
            .iter()
            .find(|f| f.name == field)
            .unwrap_or_else(|| panic!("no field {model}.{field}"))
            .field_type;
        Shape::of(schema, ty)
            .unwrap_or_else(|| panic!("{model}.{field} has no fixed shape"))
            .width(schema)
    }

    fn enum_of(n: usize) -> String {
        let variants: Vec<String> = (0..n).map(|i| format!("V{i}")).collect();
        format!("enum E{n} {{ {} }}\n", variants.join(", "))
    }

    #[test]
    fn the_stated_width_of_every_composite_kind() {
        let src = format!(
            "{}{}enum Color {{ Red, Green, Blue }}\n\
             struct Point {{\n  x: i32\n  y: i32\n  z: i64?\n}}\n\
             Target {{\n  id: +u64\n}}\n\
             Row {{\n  id: +uuid\n  a: i64?\n  b: f64?\n  c: timestamp?\n  d: u32?\n  e: i32?\n  \
             f: u64?\n  g: decimal?\n  h: uuid?\n  i: bool?\n  j: bytes(3)?\n  k: bytes(3)\n  \
             l: [u32; 3]?\n  m: [u32; 3]\n  n: Point\n  o: Point?\n  p: Color?\n  q: E255?\n  \
             r: E256?\n  s: ?Target\n  t: [Point; 2]\n  v: Color\n}}\n",
            enum_of(255),
            enum_of(256),
        );
        let schema = schema(&src);
        let table = [
            ("a", 9),
            ("b", 9),
            ("c", 9),
            ("d", 5),
            ("e", 5),
            ("f", 9),
            ("g", 17),
            ("h", 17),
            ("i", 1),
            ("j", 4),
            ("k", 3),
            ("l", 13),
            ("m", 12),
            ("n", 17),
            ("o", 18),
            ("p", 1),
            ("q", 1),
            ("r", 2),
            ("s", 9),
            ("t", 34),
            ("v", 1),
        ];
        let wrong: Vec<String> = table
            .iter()
            .filter_map(|(field, want)| {
                let got = field_width(&schema, "Row", field);
                (got != *want).then(|| format!("{field}: {got} bytes, stated {want}"))
            })
            .collect();
        assert!(wrong.is_empty(), "widths differ from the #267 table: {wrong:?}");
    }

    #[test]
    fn a_nullable_enum_is_one_byte_up_to_255_variants() {
        assert!(one_byte_enum(255), "255 variants leave 0x00 free for None");
        assert!(!one_byte_enum(256), "256 variants use every byte value, so None needs its own");
    }
}
