//! `css!`, `include_css!` and `style!`: CSS checked where it is written or included.

mod scope;
mod validate;

use std::fs;
use std::path::{Path, PathBuf};

use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Ident, LitStr, Token, Visibility};

/// One or more string literals, which are joined with a newline between them.
struct Rules {
    /// The joined text.
    text: String,
    /// The first literal, which is what a diagnostic points at.
    span: Span,
}

impl Parse for Rules {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let first = input.parse::<LitStr>()?;
        let span = first.span();
        let mut text = first.value();
        while !input.is_empty() {
            let _ = input.parse::<Option<Token![,]>>()?;
            if input.is_empty() {
                break;
            }
            let next = input.parse::<LitStr>()?;
            text.push('\n');
            text.push_str(&next.value());
        }
        Ok(Self { text, span })
    }
}

/// Expands `css!`.
pub(crate) fn expand_css(input: TokenStream) -> syn::Result<TokenStream> {
    let rules = syn::parse2::<Rules>(input)?;
    validate::validate(&rules.text, rules.span)?;
    let text = &rules.text;
    Ok(quote!(#text))
}

/// One or more comma-separated CSS file path literals.
struct FilePaths {
    /// Relative or absolute file paths, in inclusion order.
    paths: Vec<LitStr>,
}

impl Parse for FilePaths {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let punctuated = Punctuated::<LitStr, Token![,]>::parse_terminated(input)?;
        if punctuated.is_empty() {
            return Err(syn::Error::new(
                input.span(),
                "include_css! expects at least one CSS file path",
            ));
        }
        Ok(Self {
            paths: punctuated.into_iter().collect(),
        })
    }
}

/// Resolves one CSS path relative to the calling Rust source file, matching `include_str!`.
fn resolve_path(caller_file: Option<&Path>, raw_path: &str, span: Span) -> syn::Result<PathBuf> {
    let path = Path::new(raw_path);
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    let Some(caller) = caller_file else {
        return Err(syn::Error::new(
            span,
            "include_css! could not determine the calling source file",
        ));
    };
    let candidate = caller.parent().unwrap_or_else(|| Path::new("")).join(path);
    if candidate.exists() || candidate.is_absolute() {
        return Ok(candidate);
    }
    if let Some(manifest_dir) = std::env::var_os("CARGO_MANIFEST_DIR") {
        let under_manifest = PathBuf::from(manifest_dir).join(&candidate);
        if under_manifest.exists() {
            return Ok(under_manifest);
        }
    }
    Ok(candidate)
}

/// Expands `include_css!`.
pub(crate) fn expand_include_css(
    input: TokenStream,
    caller_file: Option<&Path>,
) -> syn::Result<TokenStream> {
    let files = syn::parse2::<FilePaths>(input)?;
    for lit in &files.paths {
        let raw_path = lit.value();
        let resolved = resolve_path(caller_file, &raw_path, lit.span())?;
        let text = fs::read_to_string(&resolved).map_err(|err| {
            syn::Error::new(
                lit.span(),
                format!("could not read CSS file `{raw_path}`: {err}"),
            )
        })?;
        validate::validate_file(&text, &raw_path, lit.span())?;
    }

    match files.paths.as_slice() {
        [only] => Ok(quote_spanned!(only.span() => ::core::include_str!(#only))),
        many => {
            let mut parts = Vec::with_capacity(many.len() * 2);
            for (index, lit) in many.iter().enumerate() {
                if index > 0 {
                    parts.push(quote!("\n"));
                }
                parts.push(quote_spanned!(lit.span() => ::core::include_str!(#lit)));
            }
            Ok(quote!(::core::concat!(#(#parts),*)))
        }
    }
}

/// A `style!` invocation: a visibility, a name and the rules.
struct Sheet {
    /// How visible the generated type is.
    visibility: Visibility,
    /// What the sheet is called.
    name: Ident,
    /// The rules.
    rules: Rules,
}

impl Parse for Sheet {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let visibility = input.parse::<Visibility>()?;
        let name = input.parse::<Ident>()?;
        input.parse::<Token![=>]>().map_err(|_| {
            syn::Error::new(
                name.span(),
                format!("a scoped sheet is written `style! {{ {name} => \"…\" }}`"),
            )
        })?;
        let rules = input.parse::<Rules>()?;
        Ok(Self {
            visibility,
            name,
            rules,
        })
    }
}

/// Expands `style!`.
pub(crate) fn expand_style(input: TokenStream) -> syn::Result<TokenStream> {
    let sheet = syn::parse2::<Sheet>(input)?;
    validate::validate(&sheet.rules.text, sheet.rules.span)?;
    let name = &sheet.name;
    let visibility = &sheet.visibility;
    let class = scope::class_of(&name.to_string(), &sheet.rules.text);
    let css = scope::rewrite(&sheet.rules.text, &class);
    let docs = format!("The scoped stylesheet of `{name}`.");
    let class_docs = format!(
        "The class `{name}`'s rules are written against.\n\n\
         It is what the component puts on its own root element, and it is derived from the name \
         and the text of the rules, so it is stable across builds and collides with nothing."
    );
    let css_docs = format!(
        "The rules of `{name}`, with `:scope` already resolved to [`{name}::CLASS`].\n\n\
         The text is ready to be registered as an author-origin stylesheet."
    );
    Ok(quote! {
        #[doc = #docs]
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
        #visibility struct #name {}

        impl #name {
            #[doc = #class_docs]
            pub const CLASS: &'static str = #class;

            #[doc = #css_docs]
            pub const CSS: &'static str = #css;
        }
    })
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use quote::quote;

    use super::expand_include_css;

    fn fixture_caller() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/include_css.rs")
    }

    #[test]
    fn include_css_expands_single_and_multiple_files() {
        let caller = fixture_caller();
        let single = expand_include_css(quote!("fixtures/a.css"), Some(&caller))
            .expect("valid CSS file should pass");
        assert!(single.to_string().contains("include_str"), "{single}");

        let multi = expand_include_css(quote!("fixtures/a.css", "fixtures/b.css",), Some(&caller))
            .expect("multiple valid CSS files should pass");
        let text = multi.to_string();
        assert!(text.contains("concat"), "{text}");
        assert!(text.contains("fixtures/a.css"), "{text}");
        assert!(text.contains("fixtures/b.css"), "{text}");
    }

    #[test]
    fn include_css_rejects_empty_missing_and_invalid_files() {
        let caller = fixture_caller();

        let empty =
            expand_include_css(quote!(), Some(&caller)).expect_err("empty invocation should fail");
        assert!(empty.to_string().contains("at least one"), "{empty}");

        let missing = expand_include_css(quote!("fixtures/does_not_exist.css"), Some(&caller))
            .expect_err("missing CSS file should fail");
        assert!(
            missing.to_string().contains("could not read CSS file"),
            "{missing}"
        );

        let broken = expand_include_css(quote!("fixtures/broken.css"), Some(&caller))
            .expect_err("invalid CSS file should fail");
        let msg = broken.to_string();
        assert!(msg.contains("not a comment in CSS"), "{msg}");
        assert!(msg.contains("`fixtures/broken.css`"), "{msg}");
        assert!(msg.contains("line 2"), "{msg}");
    }
}
