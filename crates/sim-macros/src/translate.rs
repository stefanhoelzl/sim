//! The translation of a function body from Rust syntax into `const fn` code that builds its IR.
//!
//! Every expression becomes `let` statements, one per op (the builder is borrowed by each call, so calls don't
//! nest), each spanned at its source, so that a type error lands on the description's line. One way each: `let`
//! (an identifier, `mut`, a tuple), assignment to a `let mut` or to the state, `if`/`else` as statement and as value
//! (a select of plain branches, else variables), `for` over a literal range (unrolled), the operators, calls of IR
//! functions and of IR arguments, the instruction's fields, the state (`isa.state.x`, `self.state.x`), the
//! built-in functions, literals, and enum constants. Anything else is an error at its span.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{
    BinOp, Block, Expr, ExprIf, GenericArgument, Ident, Lit, Member, Pat, PathArguments, Stmt,
    Type, UnOp,
};

/// The translator's errors.
pub(crate) fn err<T>(span: Span, message: impl core::fmt::Display) -> syn::Result<T> {
    Err(syn::Error::new(span, message))
}

/// The builder's name in the generated code.
pub(crate) fn builder() -> Ident {
    Ident::new("__b", Span::call_site())
}

/// What `self` is.
pub(crate) enum Context {
    /// A helper or a root of an ISA: `self` is the ISA.
    Isa,
    /// A free function: no `self`.
    Free,
    /// The operation of the instruction `owner` of the ISA `isa`, whose parameter is `param`.
    Operation {
        owner: Box<Type>,
        isa: Box<Type>,
        param: Ident,
    },
}

/// How a name is bound.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// A value handle.
    Value,
    /// A `let mut` variable.
    Var,
    /// A loop index, a compile-time `u32` below `end`.
    Index { end: u32 },
    /// The root's IR argument of this index.
    Argument(u8),
}

/// A place of the state.
enum Place<'e> {
    /// A slot: its constant.
    Slot(TokenStream),
    /// A register of a register file: its constant and the index.
    Register(TokenStream, &'e Expr),
}

const FIELD: &str = "a field is an instruction's `self.<field>` or the state's `isa.state.<field>`";

/// The built-in functions: the ops a description calls by name.
const BUILTINS: [&str; 12] = [
    "load",
    "store",
    "raise",
    "unpredictable",
    "word",
    "bits",
    "asr",
    "less_signed",
    "mul_high_unsigned",
    "mul_high_signed",
    "div_unsigned",
    "div_signed",
];

/// The translator of one function body.
pub(crate) struct Tx {
    context: Context,
    out: Vec<TokenStream>,
    temps: usize,
    scopes: Vec<Vec<(String, Kind)>>,
    /// The operation's fields, in order of first use.
    pub(crate) fields: Vec<Ident>,
    /// Whether the call being translated is a statement, whose value is dropped.
    unit: bool,
}

impl Tx {
    pub(crate) fn new(context: Context) -> Self {
        Self {
            context,
            out: Vec::new(),
            temps: 0,
            scopes: vec![Vec::new()],
            fields: Vec::new(),
            unit: false,
        }
    }

    /// Binds a value parameter.
    pub(crate) fn value(&mut self, name: &Ident) {
        self.bind(name, Kind::Value);
    }

    /// Binds the root's IR argument `index`.
    pub(crate) fn argument(&mut self, name: &Ident, index: u8) {
        self.bind(name, Kind::Argument(index));
    }

    fn bind(&mut self, name: &Ident, kind: Kind) {
        let innermost = self.scopes.len() - 1;
        self.scopes[innermost].push((name.to_string(), kind));
    }

    fn lookup(&self, name: &str) -> Option<Kind> {
        self.scopes
            .iter()
            .rev()
            .find_map(|s| s.iter().rev().find(|(n, _)| n == name).map(|(_, k)| *k))
    }

    fn temp(&mut self, span: Span) -> Ident {
        self.temps += 1;
        Ident::new(&format!("__t{}", self.temps), span)
    }

    fn emit(&mut self, t: TokenStream) {
        self.out.push(t);
    }

    /// `let t = f(__b, args);` spanned at `span`; `t`.
    fn call(&mut self, span: Span, f: &TokenStream, args: &[TokenStream]) -> TokenStream {
        let t = self.temp(span);
        let b = builder();
        self.emit(quote_spanned!(span=> let #t = #f(#b, #(#args),*);));
        quote!(#t)
    }

    /// The call of `f` on `args`: a statement if `unit`, else a value.
    fn invoke(
        &mut self,
        unit: bool,
        span: Span,
        f: &TokenStream,
        args: &[TokenStream],
    ) -> TokenStream {
        if !unit {
            return self.call(span, f, args);
        }
        let b = builder();
        self.emit(quote_spanned!(span=> #f(#b, #(#args),*);));
        quote!(())
    }

    /// The op `name` on `args`.
    fn op(&mut self, span: Span, name: &str, args: &[TokenStream]) -> TokenStream {
        let name = Ident::new(name, span);
        self.call(span, &quote!(::sim::desc::__private::ops::#name), args)
    }

    /// A statement of the op `name` on `args`.
    fn op_stmt(&mut self, span: Span, name: &str, args: &[TokenStream]) {
        let name = Ident::new(name, span);
        let b = builder();
        self.emit(quote_spanned!(span=> ::sim::desc::__private::ops::#name(#b, #(#args),*);));
    }

    /// The statements `f` emits, in a new scope: a Rust block.
    fn scoped<R>(
        &mut self,
        f: impl FnOnce(&mut Self) -> syn::Result<R>,
    ) -> syn::Result<(TokenStream, R)> {
        let saved = std::mem::take(&mut self.out);
        self.scopes.push(Vec::new());
        let r = f(self);
        self.scopes.pop();
        let body = std::mem::replace(&mut self.out, saved);
        r.map(|r| (quote!({ #(#body)* }), r))
    }

    /// The generated statements, the operation's fields read first.
    pub(crate) fn finish(self) -> Vec<TokenStream> {
        let mut out = Vec::new();
        if let Context::Operation { owner, .. } = &self.context {
            let b = builder();
            for (i, name) in self.fields.iter().enumerate() {
                let local = field_local(name);
                let index = u8::try_from(i).unwrap_or(u8::MAX);
                out.push(quote_spanned!(name.span()=>
                    let #local = ::sim::desc::__private::ops::arg(#b, #index, |s: &#owner| &s.#name);
                ));
            }
        }
        out.extend(self.out);
        out
    }

    /// The statements of `block` but its tail expression, which is returned.
    pub(crate) fn stmts<'b>(&mut self, block: &'b Block) -> syn::Result<Option<&'b Expr>> {
        let n = block.stmts.len();
        for (i, stmt) in block.stmts.iter().enumerate() {
            match stmt {
                Stmt::Expr(e, None) if i + 1 == n => return Ok(Some(e)),
                Stmt::Local(local) => self.local(local)?,
                Stmt::Expr(e, _) => self.stmt_expr(e)?,
                Stmt::Item(item) => return err(item.span(), "items aren't supported in IR"),
                Stmt::Macro(m) => return err(m.span(), "macros aren't supported in IR"),
            }
        }
        Ok(None)
    }

    /// The statements of `block`, which has no value: a tail that is an effect is a statement.
    pub(crate) fn unit_block(&mut self, block: &Block, message: &str) -> syn::Result<()> {
        if let Some(tail) = self.stmts(block)? {
            if !is_effect(tail) {
                // An unsupported construct reports itself first.
                self.expr(tail)?;
                return err(tail.span(), message);
            }
            self.stmt_expr(tail)?;
        }
        Ok(())
    }

    fn local(&mut self, local: &syn::Local) -> syn::Result<()> {
        let Some(init) = &local.init else {
            return err(local.span(), "a `let` needs a value");
        };
        if init.diverge.is_some() {
            return err(local.span(), "`let ... else` isn't supported in IR");
        }
        let names = pattern(&local.pat)?;
        let value = match (&*init.expr, names.len()) {
            (Expr::If(e), n) if n > 1 => {
                let values = self.if_values(e, n)?;
                quote!((#(#values),*))
            }
            _ => self.expr(&init.expr)?,
        };
        if let [(Some(name), mutable)] = names.as_slice() {
            self.bind_one(name, *mutable, &value);
            return Ok(());
        }
        let pats: Vec<TokenStream> = names
            .iter()
            .map(|(n, _)| n.as_ref().map_or_else(|| quote!(_), |n| quote!(#n)))
            .collect();
        self.emit(quote_spanned!(local.span()=> let (#(#pats),*) = #value;));
        for (name, mutable) in &names {
            if *mutable {
                return err(local.span(), "`mut` inside a tuple pattern isn't supported");
            }
            if let Some(name) = name {
                self.bind(name, Kind::Value);
            }
        }
        Ok(())
    }

    /// Binds `name` to `value`: a variable if `mutable`.
    fn bind_one(&mut self, name: &Ident, mutable: bool, value: &TokenStream) {
        if mutable {
            let b = builder();
            self.emit(
                quote_spanned!(name.span()=> let #name = ::sim::desc::__private::ops::var_init(#b, #value);),
            );
            self.bind(name, Kind::Var);
        } else {
            self.emit(quote_spanned!(name.span()=> let #name = #value;));
            self.bind(name, Kind::Value);
        }
    }

    fn stmt_expr(&mut self, e: &Expr) -> syn::Result<()> {
        match e {
            Expr::If(e) => self.if_stmt(e),
            Expr::ForLoop(f) => self.for_loop(f),
            Expr::Assign(a) => self.assign(a),
            Expr::Block(b) => {
                let (body, ()) =
                    self.scoped(|tx| tx.unit_block(&b.block, "a block statement has no value"))?;
                self.emit(body);
                Ok(())
            }
            Expr::Call(_) | Expr::MethodCall(_) => {
                self.unit = true;
                self.expr(e).map(drop)
            }
            other => {
                let v = self.expr(other)?;
                self.emit(quote!(let _ = #v;));
                Ok(())
            }
        }
    }

    fn assign(&mut self, a: &syn::ExprAssign) -> syn::Result<()> {
        if let Some(place) = self.place(&a.left)? {
            return self.write(place, &a.right);
        }
        let name = match &*a.left {
            Expr::Path(p) => p.path.get_ident(),
            Expr::Field(f) => match &*f.base {
                Expr::Path(p)
                    if p.path.is_ident("self")
                        || p.path.get_ident().is_some_and(|i| self.is_isa(i)) =>
                {
                    return err(a.left.span(), FIELD);
                }
                _ => None,
            },
            _ => None,
        };
        let Some(name) = name else {
            return err(
                a.left.span(),
                "an assignment is to a `let mut` variable or to the state",
            );
        };
        if self.lookup(&name.to_string()) != Some(Kind::Var) {
            return err(name.span(), format!("`{name}` isn't a `let mut` variable"));
        }
        let v = self.expr(&a.right)?;
        let b = builder();
        self.emit(quote_spanned!(a.span()=> ::sim::desc::__private::ops::var_set(#b, #name, #v);));
        Ok(())
    }

    /// Writes `value` into `place`.
    fn write(&mut self, place: Place<'_>, value: &Expr) -> syn::Result<()> {
        match place {
            Place::Slot(slot) => {
                let v = self.expr(value)?;
                self.op_stmt(value.span(), "set", &[slot, v]);
            }
            Place::Register(file, index)
                if matches!(self.context, Context::Isa) && is_15(index) =>
            {
                // R15 in the ISA: `step`, `reset`, and the branch helpers write the pc through its slot.
                let slot = quote_spanned!(index.span()=> #file.slot(::sim::desc::Reg::new(15)));
                let v = self.expr(value)?;
                self.op_stmt(value.span(), "set", &[slot, v]);
            }
            Place::Register(file, index) => {
                let n = self.register_index(index, true)?;
                let v = self.expr(value)?;
                self.op_stmt(value.span(), "set_register", &[file, n, v]);
            }
        }
        Ok(())
    }

    /// The index of a register file: a literal or a loop index as a register number of the right type.
    fn register_index(&mut self, index: &Expr, write: bool) -> syn::Result<TokenStream> {
        let ty = if write {
            quote!(::sim::desc::RegNotPc)
        } else {
            quote!(::sim::desc::Reg)
        };
        let pc = "register 15 is the pc: a state write takes a `RegNotPc`, 0 to 14";
        match index {
            Expr::Lit(syn::ExprLit {
                lit: Lit::Int(n), ..
            }) => {
                let v: u32 = n.base10_parse()?;
                if write && v == 15 {
                    return err(n.span(), pc);
                }
                Ok(self.call(
                    n.span(),
                    &quote!(::sim::desc::__private::ops::lit::<#ty>),
                    &[quote!(#v)],
                ))
            }
            Expr::Path(p)
                if p.path.get_ident().is_some_and(|i| {
                    matches!(self.lookup(&i.to_string()), Some(Kind::Index { .. }))
                }) =>
            {
                let i = &p.path.segments[0].ident;
                if let (true, Some(Kind::Index { end })) = (write, self.lookup(&i.to_string()))
                    && end > 15
                {
                    return err(i.span(), pc);
                }
                Ok(self.call(
                    i.span(),
                    &quote!(::sim::desc::__private::ops::lit::<#ty>),
                    &[quote!(#i)],
                ))
            }
            other => self.expr(other),
        }
    }

    fn if_stmt(&mut self, e: &ExprIf) -> syn::Result<()> {
        let cond = self.condition(&e.cond)?;
        self.op_stmt(e.cond.span(), "if_begin", &[cond]);
        let (then, ()) = self.scoped(|tx| {
            tx.unit_block(
                &e.then_branch,
                "an `if` statement's branch has no value; end it with `;`",
            )
        })?;
        self.emit(then);
        if let Some((_, other)) = &e.else_branch {
            self.op_stmt(e.span(), "else_begin", &[]);
            let (body, ()) = self.scoped(|tx| match &**other {
                Expr::Block(b) => tx.unit_block(
                    &b.block,
                    "an `if` statement's branch has no value; end it with `;`",
                ),
                other => tx.stmt_expr(other),
            })?;
            self.emit(body);
        }
        self.op_stmt(e.span(), "end_if", &[]);
        Ok(())
    }

    /// An `if`'s condition; `if let` isn't one.
    fn condition(&mut self, cond: &Expr) -> syn::Result<TokenStream> {
        if let Expr::Let(l) = cond {
            return err(l.span(), "`if let` isn't supported in IR");
        }
        self.expr(cond)
    }

    /// An `if` expression of one value: a select of plain branches, else a variable.
    fn if_value(&mut self, e: &ExprIf) -> syn::Result<TokenStream> {
        if let Some((_, other)) = &e.else_branch
            && let Expr::Block(other) = &**other
            && let (Some(x), Some(y)) = (plain(&e.then_branch), plain(&other.block))
        {
            let c = self.condition(&e.cond)?;
            let x = self.expr(x)?;
            let y = self.expr(y)?;
            return Ok(self.op(e.span(), "select", &[c, x, y]));
        }
        Ok(self.if_values(e, 1)?.remove(0))
    }

    /// The `n` values of an `if` expression, through variables.
    fn if_values(&mut self, e: &ExprIf, n: usize) -> syn::Result<Vec<TokenStream>> {
        let vars: Vec<Ident> = (0..n).map(|_| self.temp(e.span())).collect();
        let b = builder();
        for v in &vars {
            self.emit(
                quote_spanned!(e.span()=> let #v = ::sim::desc::__private::ops::var_new(#b);),
            );
        }
        self.if_assign(e, &vars)?;
        Ok(vars
            .iter()
            .map(|v| self.op(e.span(), "var_get", &[quote!(#v)]))
            .collect())
    }

    fn if_assign(&mut self, e: &ExprIf, vars: &[Ident]) -> syn::Result<()> {
        let cond = self.condition(&e.cond)?;
        self.op_stmt(e.cond.span(), "if_begin", &[cond]);
        let (then, ()) = self.scoped(|tx| tx.branch_into(&e.then_branch, vars))?;
        self.emit(then);
        let Some((_, other)) = &e.else_branch else {
            return err(e.span(), "an `if` with a value needs an `else`");
        };
        self.op_stmt(e.span(), "else_begin", &[]);
        let (body, ()) = self.scoped(|tx| match &**other {
            Expr::If(inner) => tx.if_assign(inner, vars),
            Expr::Block(block) => tx.branch_into(&block.block, vars),
            other => err(other.span(), "an `else` is a block or an `if`"),
        })?;
        self.emit(body);
        self.op_stmt(e.span(), "end_if", &[]);
        Ok(())
    }

    /// A branch whose value goes into `vars`.
    fn branch_into(&mut self, block: &Block, vars: &[Ident]) -> syn::Result<()> {
        let Some(tail) = self.stmts(block)? else {
            return err(
                block.span(),
                "a branch of an `if` with a value ends with its value",
            );
        };
        let values = self.values(tail, vars.len())?;
        for (var, value) in vars.iter().zip(values) {
            self.op_stmt(tail.span(), "var_set", &[quote!(#var), value]);
        }
        Ok(())
    }

    /// The `n` values of a tail expression: a tuple's elements, or one value.
    pub(crate) fn values(&mut self, tail: &Expr, n: usize) -> syn::Result<Vec<TokenStream>> {
        match tail {
            Expr::Tuple(t) if t.elems.len() == n => t.elems.iter().map(|e| self.expr(e)).collect(),
            Expr::If(i) if n > 1 => self.if_values(i, n),
            e if n == 1 => Ok(vec![self.expr(e)?]),
            e => {
                let v = self.expr(e)?;
                let temps: Vec<Ident> = (0..n).map(|_| self.temp(e.span())).collect();
                self.emit(quote_spanned!(e.span()=> let (#(#temps),*) = #v;));
                Ok(temps.iter().map(|t| quote!(#t)).collect())
            }
        }
    }

    fn for_loop(&mut self, f: &syn::ExprForLoop) -> syn::Result<()> {
        let Pat::Ident(index) = &*f.pat else {
            return err(f.pat.span(), "a `for` binds one identifier");
        };
        let Expr::Range(range) = &*f.expr else {
            return err(
                f.expr.span(),
                "a `for` runs over a literal range `a..b` (it is unrolled)",
            );
        };
        let bound = |e: &Option<Box<Expr>>| match e.as_deref() {
            Some(Expr::Lit(syn::ExprLit {
                lit: Lit::Int(n), ..
            })) => n.base10_parse::<u32>(),
            other => err(
                other.map_or(range.span(), Spanned::span),
                "a `for` bound is an integer literal",
            ),
        };
        let start = bound(&range.start)?;
        let end =
            bound(&range.end)? + u32::from(matches!(range.limits, syn::RangeLimits::Closed(_)));
        let index = index.ident.clone();
        self.scopes
            .push(vec![(index.to_string(), Kind::Index { end })]);
        let r = self.scoped(|tx| tx.unit_block(&f.body, "a `for` body has no value"));
        self.scopes.pop();
        let (body, ()) = r?;
        self.emit(quote_spanned!(f.span()=> {
            let mut #index: u32 = #start;
            while #index < #end {
                #body
                #index += 1;
            }
        }));
        Ok(())
    }

    /// The translation of a value expression: a handle.
    pub(crate) fn expr(&mut self, e: &Expr) -> syn::Result<TokenStream> {
        let span = e.span();
        match e {
            Expr::Lit(l) => self.literal(&l.lit),
            Expr::Path(p) => self.path(p),
            Expr::Field(_) | Expr::Index(_) => self.read(e),
            Expr::Paren(p) => self.expr(&p.expr),
            Expr::Group(g) => self.expr(&g.expr),
            Expr::Binary(b) => self.binary(b),
            Expr::Unary(u) => self.unary(u),
            Expr::Call(c) => self.call_expr(c),
            Expr::MethodCall(m) => self.method_call(m),
            Expr::If(i) => self.if_value(i),
            Expr::Block(b) => self.block_value(&b.block, span),
            other => unsupported(other),
        }
    }

    /// The value of a block expression.
    fn block_value(&mut self, block: &Block, span: Span) -> syn::Result<TokenStream> {
        let t = self.temp(span);
        let (body, ()) = self.scoped(|tx| {
            let Some(tail) = tx.stmts(block)? else {
                return err(span, "a block value ends with its value");
            };
            let v = tx.expr(tail)?;
            tx.emit(v);
            Ok(())
        })?;
        self.emit(quote_spanned!(span=> let #t = #body;));
        Ok(quote!(#t))
    }

    fn literal(&mut self, lit: &Lit) -> syn::Result<TokenStream> {
        let span = lit.span();
        match lit {
            Lit::Int(n) => {
                let v: u32 = n.base10_parse()?;
                Ok(self.op(span, "lit", &[quote!(#v)]))
            }
            Lit::Bool(b) => {
                let v = u32::from(b.value);
                Ok(self.call(
                    span,
                    &quote!(::sim::desc::__private::ops::lit::<::sim::desc::Bool>),
                    &[quote!(#v)],
                ))
            }
            _ => err(span, "only integer and bool literals are supported in IR"),
        }
    }

    fn path(&mut self, p: &syn::ExprPath) -> syn::Result<TokenStream> {
        let span = p.span();
        if let Some(ident) = p.path.get_ident() {
            return match self.lookup(&ident.to_string()) {
                Some(Kind::Value) => Ok(quote!(#ident)),
                Some(Kind::Var) => Ok(self.op(span, "var_get", &[quote!(#ident)])),
                Some(Kind::Index { .. }) => Ok(self.op(span, "lit", &[quote!(#ident)])),
                Some(Kind::Argument(_)) | None => {
                    err(span, format!("unknown name `{ident}` in IR"))
                }
            };
        }
        let mut ty = p.path.clone();
        ty.segments.pop();
        let ty = ty
            .segments
            .pairs()
            .map(|pair| pair.into_value().clone())
            .collect::<Vec<_>>();
        Ok(self.call(
            span,
            &quote!(::sim::desc::__private::ops::lit::<#(#ty)::*>),
            &[quote!(#p as u32)],
        ))
    }

    /// Whether `name` is the operation's ISA parameter.
    fn is_isa(&self, name: &Ident) -> bool {
        matches!(&self.context, Context::Operation { param, .. } if param == name)
    }

    /// The type whose state `base` is: `isa.state` in an operation, `self.state` in the ISA.
    fn state_of(&self, base: &Expr) -> Option<TokenStream> {
        let Expr::Field(f) = base else { return None };
        let Member::Named(state) = &f.member else {
            return None;
        };
        let Expr::Path(owner) = &*f.base else {
            return None;
        };
        if state != "state" {
            return None;
        }
        match &self.context {
            Context::Isa if owner.path.is_ident("self") => Some(quote!(Self)),
            Context::Operation { isa, param, .. } if owner.path.is_ident(param) => {
                Some(quote!(#isa))
            }
            _ => None,
        }
    }

    /// The place of the state `e` names, if it names one.
    fn place<'e>(&self, e: &'e Expr) -> syn::Result<Option<Place<'e>>> {
        let (field, index) = match e {
            Expr::Index(i) => (&*i.expr, Some(&*i.index)),
            e => (e, None),
        };
        let Expr::Field(f) = field else {
            return Ok(None);
        };
        let Some(isa) = self.state_of(&f.base) else {
            return Ok(None);
        };
        let Member::Named(name) = &f.member else {
            return err(f.member.span(), FIELD);
        };
        let upper = format_ident!("{}", name.to_string().to_uppercase(), span = name.span());
        let constant = quote_spanned!(name.span()=> <<#isa as ::sim::desc::Isa>::State>::#upper);
        Ok(Some(match index {
            Some(index) => Place::Register(constant, index),
            None => Place::Slot(constant),
        }))
    }

    /// A read of a field: the state, or the instruction's.
    fn read(&mut self, e: &Expr) -> syn::Result<TokenStream> {
        match self.place(e)? {
            Some(Place::Slot(slot)) => return Ok(self.op(e.span(), "get", &[slot])),
            Some(Place::Register(file, index)) => {
                let n = self.register_index(index, false)?;
                return Ok(self.op(e.span(), "get_register", &[file, n]));
            }
            None => {}
        }
        let Expr::Field(f) = e else {
            return err(e.span(), "indexing reads a register file: `isa.state.r[n]`");
        };
        if let Some(root) = root(e)
            && root != "self"
            && !self.is_isa(root)
            && self.lookup(&root.to_string()).is_none()
        {
            return err(root.span(), format!("unknown name `{root}` in IR"));
        }
        let is_self = matches!(&*f.base, Expr::Path(p) if p.path.is_ident("self"));
        match (&self.context, &f.member) {
            (Context::Free, _) if root(e).is_some_and(|r| r == "self") => {
                err(f.span(), "a free IR function has no `self`")
            }
            (Context::Operation { .. }, Member::Named(name)) if is_self => {
                if !self.fields.contains(name) {
                    self.fields.push(name.clone());
                }
                let local = field_local(name);
                Ok(quote!(#local))
            }
            _ => err(f.span(), FIELD),
        }
    }

    fn binary(&mut self, b: &syn::ExprBinary) -> syn::Result<TokenStream> {
        let f = match b.op {
            BinOp::Add(_) => "add",
            BinOp::Sub(_) => "sub",
            BinOp::Mul(_) => "mul",
            BinOp::BitAnd(_) | BinOp::And(_) => "and",
            BinOp::BitOr(_) | BinOp::Or(_) => "or",
            BinOp::BitXor(_) => "xor",
            BinOp::Shl(_) => "shl",
            BinOp::Shr(_) => "shr",
            BinOp::Eq(_) => "eq",
            BinOp::Ne(_) => "ne",
            BinOp::Lt(_) => "lt",
            BinOp::Le(_) => "le",
            BinOp::Gt(_) => "gt",
            BinOp::Ge(_) => "ge",
            op => return binary_error(op),
        };
        let x = self.expr(&b.left)?;
        let y = self.expr(&b.right)?;
        Ok(self.op(b.span(), f, &[x, y]))
    }

    fn unary(&mut self, u: &syn::ExprUnary) -> syn::Result<TokenStream> {
        let span = u.span();
        match u.op {
            UnOp::Not(_) => {
                let x = self.expr(&u.expr)?;
                Ok(self.op(span, "not", &[x]))
            }
            UnOp::Neg(_) => {
                let x = self.expr(&u.expr)?;
                let zero = self.op(span, "lit", &[quote!(0u32)]);
                Ok(self.op(span, "sub", &[zero, x]))
            }
            _ => err(span, "`*` isn't supported in IR"),
        }
    }

    fn args(
        &mut self,
        args: &syn::punctuated::Punctuated<Expr, syn::Token![,]>,
    ) -> syn::Result<Vec<TokenStream>> {
        args.iter().map(|a| self.expr(a)).collect()
    }

    fn call_expr(&mut self, c: &syn::ExprCall) -> syn::Result<TokenStream> {
        let unit = std::mem::take(&mut self.unit);
        let span = c.span();
        let Expr::Path(f) = &*c.func else {
            return err(c.func.span(), "only named functions can be called in IR");
        };
        if let Some(name) = f.path.get_ident()
            && let Some(Kind::Argument(index)) = self.lookup(&name.to_string())
        {
            if !c.args.is_empty() {
                return err(c.args.span(), "an IR argument is called without arguments");
            }
            return Ok(self.invoke(
                unit,
                span,
                &quote!(::sim::desc::__private::ops::call),
                &[quote!(#index)],
            ));
        }
        let last = &f.path.segments[f.path.segments.len() - 1];
        let name = last.ident.to_string();
        if f.path.segments.len() == 1 && BUILTINS.contains(&name.as_str()) {
            return self.builtin(unit, c, (&name, &last.arguments));
        }
        let args = self.args(&c.args)?;
        let f = &f.path;
        Ok(self.invoke(unit, span, &quote!(#f), &args))
    }

    /// A built-in function: `load` and `store` take their width and alignment as Rust values, `bits` its width.
    fn builtin(
        &mut self,
        unit: bool,
        c: &syn::ExprCall,
        (name, generics): (&str, &PathArguments),
    ) -> syn::Result<TokenStream> {
        let span = c.span();
        let constants = if name == "load" || name == "store" {
            2
        } else {
            0
        };
        let split = c.args.len().saturating_sub(constants);
        let mut args = Vec::new();
        for a in c.args.iter().take(split) {
            args.push(self.expr(a)?);
        }
        args.extend(c.args.iter().skip(split).map(|a| quote!(#a)));
        let ident = Ident::new(name, span);
        let f = if let PathArguments::AngleBracketed(g) = generics {
            let g = g
                .args
                .iter()
                .filter(|a| matches!(a, GenericArgument::Const(_) | GenericArgument::Type(_)));
            quote_spanned!(span=> ::sim::desc::__private::ops::#ident::<#(#g,)* _>)
        } else {
            quote_spanned!(span=> ::sim::desc::__private::ops::#ident)
        };
        Ok(self.invoke(unit, span, &f, &args))
    }

    fn method_call(&mut self, m: &syn::ExprMethodCall) -> syn::Result<TokenStream> {
        let unit = std::mem::take(&mut self.unit);
        let owner = match (&self.context, &*m.receiver) {
            (Context::Isa, Expr::Path(p)) if p.path.is_ident("self") => quote!(Self),
            (Context::Operation { isa, param, .. }, Expr::Path(p)) if p.path.is_ident(param) => {
                quote!(<#isa>)
            }
            _ => {
                return err(
                    m.span(),
                    "a method call is a helper of the ISA: `isa.f(..)` or `self.f(..)`",
                );
            }
        };
        let args = self.args(&m.args)?;
        let method = &m.method;
        Ok(self.invoke(unit, m.span(), &quote!(#owner::#method), &args))
    }
}

/// The names a `let` pattern binds: (name or `_`, mutable).
fn pattern(pat: &Pat) -> syn::Result<Vec<(Option<Ident>, bool)>> {
    match pat {
        Pat::Ident(p) if p.by_ref.is_none() && p.subpat.is_none() => {
            Ok(vec![(Some(p.ident.clone()), p.mutability.is_some())])
        }
        Pat::Wild(_) => Ok(vec![(None, false)]),
        Pat::Type(t) => pattern(&t.pat),
        Pat::Tuple(t) => {
            let mut v = Vec::new();
            for p in &t.elems {
                v.extend(pattern(p)?);
            }
            Ok(v)
        }
        other => err(
            other.span(),
            "a `let` binds an identifier or a tuple of identifiers",
        ),
    }
}

/// Whether an `if` statement's tail is an effect, which a branch may end with.
fn is_effect(e: &Expr) -> bool {
    matches!(
        e,
        Expr::Assign(_)
            | Expr::If(_)
            | Expr::ForLoop(_)
            | Expr::Block(_)
            | Expr::Call(_)
            | Expr::MethodCall(_)
    )
}

/// The one plain expression of a branch: names, fields, literals, and operators, which a select evaluates both of.
fn plain(block: &Block) -> Option<&Expr> {
    fn simple(e: &Expr) -> bool {
        match e {
            Expr::Binary(b) => simple(&b.left) && simple(&b.right),
            Expr::Unary(u) => simple(&u.expr),
            Expr::Paren(p) => simple(&p.expr),
            Expr::Lit(_) | Expr::Path(_) | Expr::Field(_) | Expr::Index(_) => true,
            _ => false,
        }
    }
    match block.stmts.as_slice() {
        [Stmt::Expr(e, None)] if simple(e) => Some(e),
        _ => None,
    }
}

/// Whether `index` is the literal 15.
fn is_15(index: &Expr) -> bool {
    matches!(index, Expr::Lit(syn::ExprLit { lit: Lit::Int(n), .. }) if n.base10_digits() == "15")
}

/// The name a field chain starts at.
fn root(e: &Expr) -> Option<&Ident> {
    match e {
        Expr::Field(f) => root(&f.base),
        Expr::Path(p) => p.path.get_ident(),
        _ => None,
    }
}

/// The local of the field `name` of an operation.
pub(crate) fn field_local(name: &Ident) -> Ident {
    format_ident!("__self_{}", name, span = name.span())
}

fn binary_error<T>(op: BinOp) -> syn::Result<T> {
    let span = op.span();
    let compound = matches!(
        op,
        BinOp::AddAssign(_)
            | BinOp::SubAssign(_)
            | BinOp::MulAssign(_)
            | BinOp::DivAssign(_)
            | BinOp::RemAssign(_)
            | BinOp::BitXorAssign(_)
            | BinOp::BitAndAssign(_)
            | BinOp::BitOrAssign(_)
            | BinOp::ShlAssign(_)
            | BinOp::ShrAssign(_)
    );
    if compound {
        return err(
            span,
            "compound assignment isn't supported in IR; write `x = x + y`",
        );
    }
    let text = quote!(#op).to_string();
    err(span, format!("the operator `{text}` isn't supported in IR"))
}

fn unsupported<T>(e: &Expr) -> syn::Result<T> {
    let span = e.span();
    let message = match e {
        Expr::Match(_) => "`match` isn't supported in IR; write an `if`/`else` chain",
        Expr::While(_) | Expr::Loop(_) => {
            "only `for` over a literal range is supported in IR (it is unrolled)"
        }
        Expr::Closure(_) => "closures aren't supported in IR",
        Expr::Cast(_) => "`as` isn't supported in IR; use `word(x)` or `bits::<N>(x)`",
        Expr::Tuple(_) => "a tuple is only a function's or a branch's value",
        Expr::Return(_) => "`return` isn't supported in IR; end the function with its value",
        Expr::Let(_) => "`if let` isn't supported in IR",
        _ => "this expression isn't supported in IR",
    };
    err(span, message)
}
