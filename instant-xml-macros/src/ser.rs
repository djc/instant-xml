use std::collections::BTreeSet;

use proc_macro2::TokenStream;
use quote::{ToTokens, quote};
use syn::spanned::Spanned;

use super::{ContainerMeta, FieldMeta, MetaItem, Mode, VariantMeta, discard_lifetimes, meta_items};
use crate::{Namespace, case::RenameRule};

pub(crate) fn to_xml(input: &syn::DeriveInput) -> TokenStream {
    let meta = match ContainerMeta::from_derive(input) {
        Ok(meta) => meta,
        Err(e) => return e.to_compile_error(),
    };

    match (&input.data, meta.mode) {
        (syn::Data::Struct(data), None) => serialize_struct(input, data, meta),
        (syn::Data::Struct(data), Some(Mode::Transparent)) => {
            serialize_inline_struct(input, data, meta)
        }
        (syn::Data::Enum(data), Some(Mode::Scalar)) => serialize_scalar_enum(input, data, meta),
        (syn::Data::Enum(data), Some(Mode::Forward)) => serialize_forward_enum(input, data, meta),
        (syn::Data::Struct(_), Some(mode)) => syn::Error::new(
            input.span(),
            format_args!("{mode:?} mode not allowed on struct type"),
        )
        .to_compile_error(),
        (syn::Data::Enum(_), Some(mode)) => syn::Error::new(
            input.span(),
            format_args!("{mode:?} mode not allowed on enum type"),
        )
        .to_compile_error(),
        (syn::Data::Enum(_), None) => {
            syn::Error::new(input.span(), "missing mode").to_compile_error()
        }
        _ => todo!(),
    }
}

fn serialize_scalar_enum(
    input: &syn::DeriveInput,
    data: &syn::DataEnum,
    meta: ContainerMeta<'_>,
) -> TokenStream {
    if meta.ns.uri.is_some() || !meta.ns.prefixes.is_empty() {
        return syn::Error::new(
            input.span(),
            "scalar enums cannot have namespace declarations",
        )
        .to_compile_error();
    } else if let Some(rename) = &meta.rename {
        return syn::Error::new(rename.span(), "scalar enums cannot be renamed").to_compile_error();
    }

    let ident = &input.ident;
    let mut variants = TokenStream::new();

    for variant in data.variants.iter() {
        let meta = match VariantMeta::from_variant(variant, &meta) {
            Ok(meta) => meta,
            Err(err) => return err.to_compile_error(),
        };

        let v_ident = &variant.ident;
        let serialize_as = meta.serialize_as;
        variants.extend(quote!(#ident::#v_ident => #serialize_as,));
    }

    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
    quote!(
        impl #impl_generics ::instant_xml::ToXml for #ident #ty_generics #where_clause {
            fn serialize<W: ::core::fmt::Write + ?::core::marker::Sized>(
                &self,
                field: Option<::instant_xml::Id<'_>>,
                serializer: &mut ::instant_xml::Serializer<W>,
            ) -> ::std::result::Result<(), ::instant_xml::Error> {
                let element = match field {
                    Some(id) => {
                        let element = serializer.write_start(id.name, id.ns, None::<::instant_xml::ser::Context<0>>)?;
                        serializer.end_start()?;
                        Some(element)
                    }
                    None => None,
                };

                serializer.write_str(match self { #variants })?;
                if let Some(element) = element {
                    serializer.write_close(element)?;
                }

                Ok(())
            }
        }
    )
}

fn serialize_forward_enum(
    input: &syn::DeriveInput,
    data: &syn::DataEnum,
    meta: ContainerMeta<'_>,
) -> TokenStream {
    if meta.rename_all != RenameRule::None {
        return syn::Error::new(
            input.span(),
            "rename_all is not allowed on wrapped enum type",
        )
        .to_compile_error();
    } else if meta.ns.uri.is_some() || !meta.ns.prefixes.is_empty() {
        return syn::Error::new(
            input.span(),
            "wrapped enums cannot have namespace declarations",
        )
        .to_compile_error();
    } else if let Some(rename) = &meta.rename {
        return syn::Error::new(rename.span(), "wrapped enums cannot be renamed")
            .to_compile_error();
    }

    let ident = &input.ident;
    let mut variants = TokenStream::new();
    for variant in data.variants.iter() {
        match &variant.fields {
            syn::Fields::Unnamed(fields) if fields.unnamed.len() == 1 => {}
            _ => {
                return syn::Error::new(
                    input.span(),
                    "wrapped enum variants must have 1 unnamed field",
                )
                .to_compile_error();
            }
        }

        for (item, span) in meta_items(&variant.attrs) {
            if !matches!(item, MetaItem::Borrow) {
                return syn::Error::new(
                    span,
                    "only 'borrow' attribute is permitted on wrapped enum variants",
                )
                .to_compile_error();
            }
        }

        let v_ident = &variant.ident;
        variants.extend(quote!(#ident::#v_ident(inner) => inner.serialize(None, serializer)?,));
    }

    let mut generics = input.generics.clone();
    for param in generics.type_params_mut() {
        param
            .bounds
            .push(syn::parse_str("::instant_xml::ToXml").unwrap());
    }

    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
    quote!(
        impl #impl_generics ::instant_xml::ToXml for #ident #ty_generics #where_clause {
            fn serialize<W: ::core::fmt::Write + ?::core::marker::Sized>(
                &self,
                field: Option<::instant_xml::Id<'_>>,
                serializer: &mut ::instant_xml::Serializer<W>,
            ) -> ::std::result::Result<(), ::instant_xml::Error> {
                use ::instant_xml::ToXml as _;

                match self {
                    #variants
                }

                Ok(())
            }
        };
    )
}

fn serialize_struct(
    input: &syn::DeriveInput,
    data: &syn::DataStruct,
    meta: ContainerMeta<'_>,
) -> TokenStream {
    let mut out = StructOutput::default();
    match &data.fields {
        syn::Fields::Named(fields) => {
            if let Err(err) = out.named_fields(fields, false, &meta) {
                return err;
            }
        }
        syn::Fields::Unnamed(fields) => {
            if let Err(err) = out.unnamed_fields(fields, false) {
                return err;
            }
        }
        syn::Fields::Unit => out.body.extend(quote!(serializer.end_empty()?;)),
    }

    let default_namespace = meta.default_namespace();
    let force_prefix = meta.force_prefix;
    let cx_len = meta.ns.prefixes.len();
    let mut context = quote!(
        let mut new = ::instant_xml::ser::Context::<#cx_len>::default();
        new.default_ns = #default_namespace;
        new.force_prefix = #force_prefix;
    );

    for (i, (prefix, ns)) in meta.ns.prefixes.iter().enumerate() {
        context.extend(quote!(
            new.prefixes[#i] = ::instant_xml::ser::Prefix { ns: #ns, prefix: #prefix };
        ));
    }

    let mut generics = input.generics.clone();
    for param in generics.type_params_mut() {
        param
            .bounds
            .push(syn::parse_str("::instant_xml::ToXml").unwrap());
    }

    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
    let tag = meta.tag();
    let ident = &input.ident;

    quote!(
        impl #impl_generics ::instant_xml::ToXml for #ident #ty_generics #where_clause {
            fn serialize<W: ::core::fmt::Write + ?::core::marker::Sized>(
                &self,
                field: Option<::instant_xml::Id<'_>>,
                serializer: &mut ::instant_xml::Serializer<W>,
            ) -> ::std::result::Result<(), ::instant_xml::Error> {
                use ::instant_xml::ToXml as _;

                // Start tag
                #context
                let element = serializer.write_start(#tag, #default_namespace, Some(new))?;

                // Finalize start element
                #out
                Ok(())
            }
        };
    )
}

fn serialize_inline_struct(
    input: &syn::DeriveInput,
    data: &syn::DataStruct,
    meta: ContainerMeta<'_>,
) -> TokenStream {
    if !meta.ns.prefixes.is_empty() {
        return syn::Error::new(
            input.span(),
            "inline structs cannot have namespace declarations",
        )
        .to_compile_error();
    } else if let Some(ns) = meta.ns.uri {
        return syn::Error::new(
            ns.span(),
            "inline structs cannot have namespace declarations",
        )
        .to_compile_error();
    } else if let Some(rename) = meta.rename {
        return syn::Error::new(rename.span(), "inline structs cannot be renamed")
            .to_compile_error();
    } else if meta.force_prefix {
        return syn::Error::new(
            input.span(),
            "inline structs cannot have force_prefix declaration",
        )
        .to_compile_error();
    }

    let mut out = StructOutput::default();
    match &data.fields {
        syn::Fields::Named(fields) => {
            if let Err(err) = out.named_fields(fields, true, &meta) {
                return err;
            }
        }
        syn::Fields::Unnamed(fields) => {
            if let Err(err) = out.unnamed_fields(fields, true) {
                return err;
            }
        }
        syn::Fields::Unit => out.body.extend(quote!(serializer.end_empty()?;)),
    }

    let mut generics = input.generics.clone();
    for param in generics.type_params_mut() {
        param
            .bounds
            .push(syn::parse_str("::instant_xml::ToXml").unwrap());
    }

    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
    let ident = &input.ident;
    quote!(
        impl #impl_generics ::instant_xml::ToXml for #ident #ty_generics #where_clause {
            fn serialize<W: ::core::fmt::Write + ?::core::marker::Sized>(
                &self,
                field: Option<::instant_xml::Id<'_>>,
                serializer: &mut ::instant_xml::Serializer<W>,
            ) -> ::std::result::Result<(), ::instant_xml::Error> {
                use ::instant_xml::ToXml as _;

                #out
                Ok(())
            }
        };
    )
}

#[derive(Default)]
struct StructOutput {
    body: TokenStream,
    attributes: TokenStream,
    borrowed: BTreeSet<syn::Lifetime>,
}

impl StructOutput {
    fn named_fields(
        &mut self,
        fields: &syn::FieldsNamed,
        inline: bool,
        meta: &ContainerMeta<'_>,
    ) -> Result<(), TokenStream> {
        let fields = fields
            .named
            .iter()
            .map(|field| FieldMeta::from_field(field, meta).map(|meta| (field, meta)))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|err| err.to_compile_error())?;

        let mut attrs_only = true;
        let mut direct = None;
        for (field, field_meta) in &fields {
            if !field_meta.attribute {
                attrs_only = false;
            }

            if direct.is_some() {
                return Err(
                    syn::Error::new(field.span(), "direct field must be the last")
                        .into_compile_error(),
                );
            }

            if field_meta.direct {
                direct = Some(present(
                    field.ident.as_ref().unwrap(),
                    field_meta.skip_serializing_if.as_ref(),
                ));
            }
        }

        if !inline {
            self.body.extend(match (attrs_only, &direct) {
                (true, _) => quote!(serializer.end_empty()?;),
                (false, Some(present)) => quote!(
                    match #present {
                        true => serializer.end_start()?,
                        false => serializer.end_empty()?,
                    }
                ),
                (false, None) => quote!(serializer.end_start()?;),
            })
        }

        for (field, field_meta) in fields {
            if let Err(err) = self.named_field(field, field_meta, meta) {
                return Err(err.to_compile_error());
            }

            if inline && !self.attributes.is_empty() {
                return Err(syn::Error::new(
                    field.span(),
                    "no attributes allowed on inline structs",
                )
                .to_compile_error());
            }
        }

        if !inline && !attrs_only {
            self.body.extend(match direct {
                Some(present) => quote!(
                    match #present {
                        true => serializer.write_close(element)?,
                        false => (),
                    }
                ),
                None => quote!(serializer.write_close(element)?;),
            });
        }

        Ok(())
    }

    fn named_field(
        &mut self,
        field: &syn::Field,
        field_meta: FieldMeta,
        meta: &ContainerMeta<'_>,
    ) -> Result<(), syn::Error> {
        let field_name = field.ident.as_ref().unwrap();

        let tag = field_meta.tag;
        let default_ns = match &meta.ns.uri {
            Some(ns) => quote!(#ns),
            None => quote!(""),
        };

        if field_meta.attribute {
            if field_meta.direct {
                return Err(syn::Error::new(
                    field.span(),
                    "direct attribute is not supported on attributes",
                ));
            }

            let (ns, error) = match &field_meta.ns.uri {
                Some(Namespace::Path(path)) => match path.get_ident() {
                    Some(path) => (quote!(#path), quote!()),
                    None => (
                        quote!(""),
                        syn::Error::new(
                            field_meta.ns.uri.span(),
                            "attribute namespace must be a prefix identifier",
                        )
                        .into_compile_error(),
                    ),
                },
                Some(Namespace::Literal(_)) => (
                    quote!(""),
                    syn::Error::new(
                        field_meta.ns.uri.span(),
                        "attribute namespace must be a prefix identifier",
                    )
                    .into_compile_error(),
                ),
                None => (quote!(""), quote!()),
            };

            let present = present(field_name, field_meta.skip_serializing_if.as_ref());
            self.attributes.extend(quote!(
                #error
                if #present {
                    serializer.write_attr(#tag, #ns, &self.#field_name)?;
                }
            ));
            return Ok(());
        }

        let ns = match field_meta.ns.uri {
            Some(ref ns) => quote!(#ns),
            None => default_ns,
        };

        let mut no_lifetime_type = field.ty.clone();
        discard_lifetimes(&mut no_lifetime_type, &mut self.borrowed, false, true);
        let serialize = if let Some(with) = field_meta.serialize_with {
            if field_meta.direct {
                return Err(syn::Error::new(
                    field.span(),
                    "direct serialization is not supported with `serialize_with`",
                ));
            }

            let path = with.to_string();
            let path = syn::parse_str::<syn::Path>(path.trim_matches('"')).map_err(|err| {
                syn::Error::new(
                    with.span(),
                    format!("failed to parse serialize_with as path: {err}"),
                )
            })?;

            quote!(#path(&self.#field_name, serializer)?;)
        } else if field_meta.direct {
            quote!(
                <#no_lifetime_type as ::instant_xml::ToXml>::serialize(
                    &self.#field_name, None, serializer
                )?;
            )
        } else {
            quote!(
                <#no_lifetime_type as ::instant_xml::ToXml>::serialize(
                    &self.#field_name,
                    Some(::instant_xml::Id { ns: #ns, name: #tag }),
                    serializer,
                )?;
            )
        };

        self.body.extend(match field_meta.skip_serializing_if {
            Some(skip) => quote!(
                if !#skip(&self.#field_name) {
                    #serialize
                }
            ),
            None => serialize,
        });

        Ok(())
    }

    fn unnamed_fields(
        &mut self,
        fields: &syn::FieldsUnnamed,
        inline: bool,
    ) -> Result<(), TokenStream> {
        if !inline {
            self.body.extend(quote!(serializer.end_start()?;));
        }

        for (index, field) in fields.unnamed.iter().enumerate() {
            if let Err(err) = self.unnamed_field(field, index) {
                return Err(err.to_compile_error());
            }
        }

        if !inline {
            self.body.extend(quote!(serializer.write_close(element)?;));
        }

        Ok(())
    }

    fn unnamed_field(&mut self, field: &syn::Field, index: usize) -> Result<(), syn::Error> {
        if !field.attrs.is_empty() {
            return Err(syn::Error::new(
                field.span(),
                "unnamed fields cannot have attributes",
            ));
        }

        let mut no_lifetime_type = field.ty.clone();
        discard_lifetimes(&mut no_lifetime_type, &mut self.borrowed, false, true);
        let index = syn::Index::from(index);
        self.body.extend(quote!(
            self.#index.serialize(None, serializer)?;
        ));

        Ok(())
    }
}

fn present(field_name: &syn::Ident, skip_serializing_if: Option<&syn::Path>) -> TokenStream {
    match skip_serializing_if {
        Some(skip) => quote!(!#skip(&self.#field_name) && self.#field_name.present()),
        None => quote!(self.#field_name.present()),
    }
}

impl ToTokens for StructOutput {
    fn to_tokens(&self, tokens: &mut TokenStream) {
        self.attributes.to_tokens(tokens);
        self.body.to_tokens(tokens);
    }
}
