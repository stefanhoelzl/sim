//! The model module (`#[model]`, model.md "The model module"): one module with the description, a `pub struct`
//! named after the module (`mod usart` holds `Usart`), and the private `struct Model` with its cells and methods.
//!
//! `#[model(regs = usart_regs)]` hands the module to the register list's macro, `usart_regs! { @model { args }
//! { module } }`, which calls `__model!` with the list appended ([`list`]); without `regs` the attribute expands the
//! module at once, with no registers. The expansion replaces the two structs and the `impl Model` blocks:
//! - the description holds its parameters and gets the typestate builder ([`describe`]);
//! - `Model` holds the parameters read-only (`Param<T>`), its cells, and the register block; the generated
//!   constructor and reset write every cell's reset value ([`body`]);
//! - the read and write methods move into a hidden trait, so model code can't call them ([`hooks`]);
//! - a path `self.cr1.ue` to a register field becomes the field's cell ([`fields`]);
//! - each register gets a hidden word read and write for GPDMA's kept engine ([`words`]), until the DMA beat
//!   engine's rebuild reads fields instead.
//!
//! ```text
//!  #[model(regs = x_regs)] mod x { .. }
//!        │
//!        ▼
//!  x_regs! { @model { args } { mod x { .. } } }      (the list's macro_rules!)
//!        │
//!        ▼
//!  __model! { { args } { mod x { .. } } { <register list> } }
//!        │
//!        ▼
//!  mod x { pub struct X, XBuilder<S>, pub struct Model, mod __hooks, the register block, .. }
//! ```

mod alias;
mod body;
mod bus;
mod check;
mod continuous;
mod cores;
mod deferred;
mod describe;
mod entries;
mod fields;
mod handles;
mod hooks;
mod inputs;
pub(crate) mod list;
mod outputs;
mod port_index;
mod ports;
mod react;
mod reset_kind;
mod traits;
mod trigger;
mod words;

use proc_macro2::TokenStream;
use quote::{ToTokens, quote};
use syn::parse::{Parse, ParseStream};
use syn::{Error, Ident, Item, ItemEnum, ItemImpl, ItemMod, ItemStruct, Path, Token, Type};

pub(crate) use port_index::derive as derive_port_index;
pub(crate) use reset_kind::derive as derive_reset_kind;

/// The path of the framework items the expansion names.
fn private() -> TokenStream {
    quote!(::sim_periph::__private)
}

/// The name `__<what>_<name>` of a hidden item the expansion generates for the item `name` of the source (an entry,
/// a guard, a sampling clock), without the `r#` of a raw `name`.
fn hidden(what: &str, name: &Ident) -> Ident {
    let name = syn::ext::IdentExt::unraw(name).to_string();
    quote::format_ident!("__{what}_{name}")
}

/// `#[model]`; errors become `compile_error!`.
pub(crate) fn model(attr: &TokenStream, item: TokenStream) -> TokenStream {
    attribute(attr, item).unwrap_or_else(Error::into_compile_error)
}

fn attribute(attr: &TokenStream, item: TokenStream) -> syn::Result<TokenStream> {
    let options: Options = syn::parse2(attr.clone())?;
    let module: ItemMod = syn::parse2(item)?;
    match &options.regs {
        // The list's macro hands the arguments back to `__model!` unparsed, `regs` among them, which names the
        // module of the register constants.
        Some(regs) => Ok(quote!(#regs! { @model { #attr } { #module } })),
        None => expand(
            module,
            &list::List {
                window: None,
                regs: Vec::new(),
            },
            &options,
        ),
    }
}

/// The options of a model, each at most once, in any order (the window's size is the register list's, [`list`]):
/// - `core`: the description of a core ([`cores`]);
/// - `check = <path>`: the model's access check, a `&self` method ([`check`]), run before the access rules
///   (`#[access(..)]`); without it, the rules alone decide. Kept until the bus policies of the element traits replace
///   it (`DV3-model-check`).
/// - `unmapped = <variant>`: what an offset without a register answers, by that `Unmapped` (`Fault`: a bus error);
///   without it, `Unmapped::RazWi`. Kept as long as `check`.
///
/// The list's macro adds `regs = <x>_regs`, its own name, which names the module of the register constants.
#[derive(Default)]
pub(crate) struct Options {
    pub(crate) core: bool,
    pub(crate) regs: Option<Path>,
    pub(crate) check: Option<Path>,
    pub(crate) unmapped: Option<Ident>,
}

/// The refusal of an unknown or repeated option.
const OPTIONS: &str = "`#[model]` takes `regs = <x>_regs`, `core`, `check = <method>` and \
     `unmapped = <Unmapped variant>`, each once";

/// The value after `=` into `slot`; `false` (and nothing parsed) where `slot` holds one already.
fn set<T: Parse>(slot: &mut Option<T>, input: ParseStream<'_>) -> syn::Result<bool> {
    if slot.is_some() {
        return Ok(false);
    }
    input.parse::<Token![=]>()?;
    *slot = Some(input.parse()?);
    Ok(true)
}

impl Parse for Options {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut options = Self::default();
        while !input.is_empty() {
            let key: Ident = input.parse()?;
            let fresh = match key.to_string().as_str() {
                "core" => !std::mem::replace(&mut options.core, true),
                "regs" => set(&mut options.regs, input)?,
                "check" => set(&mut options.check, input)?,
                "unmapped" => set(&mut options.unmapped, input)?,
                _ => false,
            };
            if !fresh {
                return Err(Error::new(key.span(), OPTIONS));
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(options)
    }
}

/// `__model!`: `{ args } { module } { register list }`; errors become `compile_error!`.
pub(crate) fn callback(input: TokenStream) -> TokenStream {
    syn::parse2::<Callback>(input)
        .and_then(|c| expand(c.module, &c.list, &c.options))
        .unwrap_or_else(Error::into_compile_error)
}

struct Callback {
    module: ItemMod,
    list: list::List,
    options: Options,
}

impl Parse for Callback {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let (args, module, list);
        syn::braced!(args in input);
        syn::braced!(module in input);
        syn::braced!(list in input);
        Ok(Self {
            options: args.parse()?,
            module: module.parse()?,
            list: list.parse()?,
        })
    }
}

/// The parts of a model module the expansion reads.
struct Parts {
    description: ItemStruct,
    model: ItemStruct,
    /// The `#[alias(..)]` attributes, taken off `Model`.
    aliases: alias::Aliases,
    /// The `#[derive(ResetKind)]` enum, if the model names its reset kinds (one or more); without it, the model has
    /// one unnamed kind.
    reset: Option<Ident>,
    /// The kinds of the reset enum, in declaration order (their `ResetKind` index); none without one.
    kinds: Vec<Ident>,
    /// The `impl Model` blocks.
    impls: Vec<ItemImpl>,
    /// Every other item, unchanged.
    rest: Vec<Item>,
    /// Whether an item implements `MasterPorts` for `Model`, and the position handles the model declares.
    traits: handles::Traits,
}

impl Parts {
    /// Sorts the items of `module` (named `name`) into the parts; an error for a second description, `struct
    /// Model`, or reset-kind enum. The reset-kind enum may have any visibility in the source: the expansion makes it
    /// `pub`, because the description's `ModelDef` names it (`type Reset`), as it makes `Model` `pub` in its
    /// hidden module.
    fn of(name: &Ident, items: Vec<Item>) -> syn::Result<Self> {
        let description = describe::name_of(name);
        let (mut described, mut the_model, mut kinds) = (None, None, None);
        let mut variants = Vec::new();
        let (mut impls, mut rest, mut master) = (Vec::new(), Vec::new(), false);
        let mut selector = false;
        for item in items {
            match item {
                Item::Struct(s) if s.ident == description => {
                    first(&mut described, s, "a model module holds one description")?;
                }
                Item::Struct(s) if s.ident == "Model" => {
                    first(&mut the_model, s, "a model module holds one `struct Model`")?;
                }
                Item::Impl(i) if is_model_impl(&i) => impls.push(i),
                Item::Enum(e) if derives_reset_kind(&e) => {
                    first(
                        &mut kinds,
                        e.ident.clone(),
                        "a model has one `#[derive(ResetKind)]` enum",
                    )?;
                    variants = e.variants.iter().map(|v| v.ident.clone()).collect();
                    rest.push(Item::Enum(public(e)));
                }
                other => {
                    master |= handles::is_master(&other);
                    selector |= handles::is_selector(&other);
                    rest.push(other);
                }
            }
        }
        let missing = |what: String| Error::new(name.span(), what);
        let mut model: ItemStruct =
            the_model.ok_or_else(|| missing("a model module holds `struct Model`".to_owned()))?;
        let aliases = alias::Aliases::take(&mut model)?;
        let declared = handles::Declared::take(&mut impls)?;
        Ok(Self {
            description: described.ok_or_else(|| {
                missing(format!(
                    "a model module holds its description, `pub struct {description}`"
                ))
            })?,
            model,
            aliases,
            reset: kinds,
            kinds: variants,
            impls,
            rest,
            traits: handles::Traits {
                master,
                selector,
                declared,
            },
        })
    }
}

/// Position `n` among a model's `what` (inputs, value outputs, or streams) as the generated tables carry it, a
/// `u16`; an error at `span` past `u16::MAX`.
fn position(n: usize, span: proc_macro2::Span, what: &str) -> syn::Result<u16> {
    u16::try_from(n).map_err(|_wide| {
        Error::new(
            span,
            format!("a model has at most 65536 {what}: the port table numbers them in 16 bits"),
        )
    })
}

/// The enum `e`, `pub` (a `pub` it has keeps its span).
fn public(mut e: ItemEnum) -> ItemEnum {
    if !matches!(e.vis, syn::Visibility::Public(_)) {
        e.vis = syn::Visibility::Public(Token![pub](e.enum_token.span));
    }
    e
}

/// Puts `item` into `slot`; the error `message` at `item` where `slot` holds one already.
fn first<T: ToTokens>(slot: &mut Option<T>, item: T, message: &str) -> syn::Result<()> {
    if slot.is_some() {
        return Err(Error::new_spanned(item, message));
    }
    *slot = Some(item);
    Ok(())
}

/// Whether `i` is an inherent `impl Model`.
fn is_model_impl(i: &ItemImpl) -> bool {
    i.trait_.is_none() && matches!(&*i.self_ty, Type::Path(p) if p.path.is_ident("Model"))
}

/// Whether `e` has `#[derive(.., ResetKind, ..)]`.
fn derives_reset_kind(e: &ItemEnum) -> bool {
    e.attrs
        .iter()
        .filter(|a| a.path().is_ident("derive"))
        .any(|a| {
            a.parse_args_with(syn::punctuated::Punctuated::<Path, Token![,]>::parse_terminated)
                .is_ok_and(|paths| {
                    paths
                        .iter()
                        .any(|p| p.segments.last().is_some_and(|s| s.ident == "ResetKind"))
                })
        })
}

/// The items of the module `ident` with the content `content`; an error for a module without its items inline.
fn inline(
    ident: &Ident,
    content: Option<(syn::token::Brace, Vec<Item>)>,
) -> syn::Result<Vec<Item>> {
    let Some((_, items)) = content else {
        return Err(Error::new(
            ident.span(),
            "`#[model]` goes on a module with its items inline",
        ));
    };
    Ok(items)
}

/// The expansion of the model module `module` with the register list `list`.
fn expand(module: ItemMod, list: &list::List, options: &Options) -> syn::Result<TokenStream> {
    let ItemMod {
        attrs,
        vis,
        unsafety,
        mod_token,
        ident,
        content,
        ..
    } = module;
    let body = items(&ident, inline(&ident, content)?, list, options)?;
    let unsafety = unsafety.map(ToTokens::into_token_stream);
    Ok(quote! {
        #(#attrs)*
        #vis #unsafety #mod_token #ident {
            #body
        }
    })
}

/// The items of the model module `ident` with the items `items`, the register list `list` and the options `opts`,
/// expanded.
fn items(
    ident: &Ident,
    items: Vec<Item>,
    list: &list::List,
    opts: &Options,
) -> syn::Result<TokenStream> {
    let mut parts = Parts::of(ident, items)?;
    let description = describe::Description::of(&parts.description)?;
    let (mut model, inputs, streams) =
        body::Model::of(&parts.model, &description, parts.reset.as_ref(), list)?;
    let outputs = outputs::Outputs::of(&parts.impls, &description.name)?;
    outputs::mark_views(&mut parts.impls);
    let streams = outputs::Streams(streams);
    let first_clock = outputs.first_clock_port(&streams);
    let continuous =
        continuous::Continuous::take(&mut parts.impls, &description.name, parts.reset.as_ref())?;
    model.anchors = continuous.field().cloned();
    let deferred = deferred::Deferred::take(&mut parts.impls, model.deferral())?;
    let reactions = react::Reactions::take(&mut parts.impls, &description.name, &inputs)?;
    let reacts = reactions.to_inputs(&inputs);
    let methods = ports::methods(&inputs, &reacts, reactions.noted());
    parts.impls.extend(methods);
    parts.impls.extend(reactions.methods());
    let table = ports::generate(
        &inputs,
        &reacts,
        &reactions,
        &parts.kinds,
        (&outputs, &streams.defs()),
    )?;
    let hooks = hooks::Hooks::take(parts.impls, &mut model.regs, &description)?;
    let (store, kept) = inputs::generate(&description.name, &model.sampled());
    let traits = traits::generate(
        &description,
        &model.regs,
        parts.reset.as_ref(),
        &reactions,
        &traits::Members {
            inputs: &store,
            ports: &table,
            outputs: &outputs,
            time: &continuous.model_items(&inputs, &first_clock, (&outputs, &streams)),
            pins: &handles::pin_members(&inputs, &outputs),
            deferred: &deferred.generate(),
            core: &cores::Core::of(opts.core, &description.name, &inputs)?,
            traits: &parts.traits,
        },
    );
    let (rest, given) = (&parts.rest, parts.traits);
    let generated = [
        description.generate(),
        handles::generate(&description, (&inputs, rest, given), (&outputs, &streams))?,
        continuous.clock_handles(&description, &first_clock),
        entries::generate(&inputs, &store),
        model.generate(),
        continuous.generate(),
        hooks.generate(&model.regs),
        reactions.generate(),
        outputs.generate(),
        streams.entries(),
        kept,
        check::block(opts.regs.as_ref(), &model.regs),
        bus::generate(&model.regs, &hooks, (opts, list, &parts.aliases))?,
        traits,
    ];
    Ok(quote!(#(#rest)* #(#generated)*))
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
