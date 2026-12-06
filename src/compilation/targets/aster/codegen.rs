//! Lowering Juno to verified AVM1 bytecode for the Aster target.
//!
//! The target compiles structural objects to AVM structs with a canonical field
//! order. Values are managed references; the language has no pointer,
//! allocation, or free syntax. The Aster VM owns the heap and its collector.

use crate::ast::{
    ArrayEntry, BinaryOp, Block, CallArg, CatchClause, ClassDecl, Expr, Field, Function,
    ObjectEntry, Param, Pattern, Program, Span, Stmt, SwitchCase, TemplatePart, Ty, UnaryOp,
    UpdateOp,
};
use crate::avm::abi::{self, HostResult};
use crate::avm::asm::{Assembler, ModuleBuilder};
use crate::avm::format::Type;
use crate::avm::isa::Op;
use crate::error::Error;
use crate::sdk::{Interface, Sdk, SdkFunction};
use crate::types::TypeTable;
use std::collections::{BTreeMap, BTreeSet};

const REGISTER_COUNT: u16 = 64;
const LOCAL_BASE: u8 = 16;
const LOCAL_END: u8 = 32;
const TEMP_BASE: u8 = 32;
const TEMP_COUNT: u8 = 32;
const PAGE_SIZE: usize = 4096;

#[derive(Clone, Debug)]
pub struct CompiledModule {
    pub module: Vec<u8>,
    pub exports: Vec<String>,
    pub permissions: Vec<String>,
}

#[derive(Clone, Debug)]
struct ResolvedImport {
    interface: String,
    method: String,
    params: Vec<Ty>,
    ret: Ty,
    permission: Option<&'static str>,
}

#[derive(Clone, Debug)]
struct FunctionInfo {
    index: u32,
    params: Vec<Ty>,
    required: usize,
    rest: bool,
    ret: Ty,
    is_async: bool,
}

#[derive(Clone, Debug)]
struct ClosureInfo {
    function_index: u32,
    params: Vec<Param>,
    ret: Ty,
    body: Block,
    is_async: bool,
    dynamic_this: bool,
    this_ty: Option<Ty>,
    captures: Vec<String>,
    capture_types: BTreeMap<String, Ty>,
    with_captures: Vec<(String, Ty)>,
    env: BTreeMap<String, Ty>,
    compiled: bool,
    registered: bool,
}

#[derive(Clone, Debug)]
struct MethodInfo {
    index: u32,
    params: Vec<Ty>,
    required: usize,
    rest: bool,
    ret: Ty,
}

#[derive(Clone, Debug)]
struct ClassInfo {
    name: String,
    decl: ClassDecl,
    env: BTreeMap<String, Ty>,
    fields: Vec<Field>,
    defaults: BTreeMap<String, Expr>,
    readonly: BTreeSet<String>,
    base: Option<String>,
    constructor: Option<Function>,
    new_function: u32,
    new_params: Vec<Ty>,
    new_required: usize,
    new_rest: bool,
    methods: BTreeMap<String, MethodInfo>,
}

#[derive(Clone, Debug)]
struct VariantInfo {
    ordinal: i32,
    payload: Vec<Ty>,
}

#[derive(Clone, Debug)]
struct EnumInfo {
    name: String,
    variants: BTreeMap<String, VariantInfo>,
    all_simple: bool,
}

#[derive(Clone, Debug)]
struct EnumPattern {
    enum_name: String,
    variant: String,
    bindings: Vec<Expr>,
}

#[derive(Clone, Debug)]
struct ThunkInfo {
    index: u32,
    params: Vec<Ty>,
    ret: Ty,
    import: usize,
}

enum CallTarget {
    Local(FunctionInfo),
    Import(usize),
    Method {
        info: MethodInfo,
        object: Expr,
    },
    Closure {
        callee: Expr,
        params: Vec<Ty>,
        ret: Ty,
        is_async: bool,
        dynamic_this: bool,
    },
    MapMethod {
        object: Expr,
        method: String,
        args: Vec<CallArg>,
    },
    ArrayMethod {
        object: Expr,
        method: String,
        args: Vec<CallArg>,
    },
    Extension {
        info: FunctionInfo,
        object: Expr,
        args: Vec<CallArg>,
    },
    AsyncMethod {
        object: Expr,
        method: String,
        args: Vec<CallArg>,
    },
    StringMethod {
        object: Expr,
        method: String,
        args: Vec<CallArg>,
    },
    EnumConstruct {
        enum_name: String,
        variant: String,
        args: Vec<CallArg>,
    },
    Dynamic {
        callee: Expr,
    },
}

pub fn compile(program: &Program, sdk: &Sdk) -> Result<CompiledModule, Error> {
    let mut program = program.clone();
    apply_decorators(&mut program)?;
    let mut next_closure = 1_000_000_000usize;
    for function in &mut program.functions {
        renumber_closures(function, &mut next_closure);
    }
    for class in &mut program.classes {
        if let Some(constructor) = &mut class.constructor {
            renumber_closures(constructor, &mut next_closure);
        }
        for method in &mut class.methods {
            renumber_closures(method, &mut next_closure);
        }
    }
    let program = &program;
    let types = TypeTable::new(program)?;
    for alias in &program.types {
        if alias.params.is_empty() {
            types.resolve(&Ty::Named(alias.name.clone()))?;
        } else {
            let env = generic_env(&alias.params);
            types.resolve_with(&alias.ty, &env)?;
        }
    }

    let mut builder = ModuleBuilder::new();
    let mut functions: BTreeMap<String, FunctionInfo> = BTreeMap::new();

    for function in &program.functions {
        if function.external {
            return Err(Error::new(
                function.span,
                "extern functions are only allowed in SDK files",
            ));
        }
        if !function.type_params.is_empty() {
            continue;
        }
        if functions.contains_key(&function.name) {
            return Err(Error::new(
                function.span,
                format!("duplicate function '{}'", function.name),
            ));
        }
        let env = generic_env(&function.type_params);
        let params = resolve_params(&types, &function.params, &env)?;
        let ret = types.resolve_with(&function.ret, &env)?;
        let signature = builder.type_function(&avm_types(&params), avm_result(&ret));
        let index = builder.function(signature, REGISTER_COUNT);
        functions.insert(
            function.name.clone(),
            FunctionInfo {
                index,
                params,
                required: required_params(&function.params),
                rest: function
                    .params
                    .last()
                    .map(|param| param.rest)
                    .unwrap_or(false),
                ret,
                is_async: function.is_async,
            },
        );
    }

    let main = functions
        .get("main")
        .ok_or_else(|| Error::plain("missing `function main` entry point"))?;
    let main_function = program
        .functions
        .iter()
        .find(|function| function.name == "main")
        .expect("main function exists");
    if !main_function.exported {
        return Err(Error::new(main_function.span, "`main` must be exported"));
    }
    if !main.params.is_empty() {
        return Err(Error::new(
            main_function.span,
            "`main` must not take parameters",
        ));
    }
    if main.ret != Ty::Int {
        return Err(Error::new(
            main_function.span,
            "`main` must return `number` so it matches the AVM entry signature",
        ));
    }
    if main.is_async {
        return Err(Error::new(
            main_function.span,
            "`main` cannot be async; the AVM entry point is synchronous",
        ));
    }

    let mut ctx = ModuleContext {
        builder,
        imports: ImportTable::default(),
        data: DataPool::default(),
        structs: BTreeMap::new(),
        closures: BTreeMap::new(),
        classes: BTreeMap::new(),
        class_decls: program
            .classes
            .iter()
            .map(|class| (class.name.clone(), class.clone()))
            .collect(),
        pending_classes: Vec::new(),
        compiled_classes: BTreeSet::new(),
        planned_classes: BTreeSet::new(),
        enums: BTreeMap::new(),
        thunks: Vec::new(),
        import_thunks: BTreeMap::new(),
        namespaces: program.namespaces.iter().cloned().collect(),
        functions,
        generic_functions: program
            .functions
            .iter()
            .filter(|function| !function.type_params.is_empty())
            .map(|function| (function.name.clone(), function.clone()))
            .collect(),
        pending_specializations: Vec::new(),
        specialization_envs: BTreeMap::new(),
        specialization_decls: BTreeMap::new(),
        compiled_specializations: BTreeSet::new(),
        next_closure_id: 2_000_000_000,
    };

    register_enums(&mut ctx, program, &types)?;
    register_classes(&mut ctx, program, &types)?;

    let mut boxed: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for function in &program.functions {
        if let Some(body) = &function.body {
            plan_closures(
                &format!("fn:{}", function.name),
                &function.params,
                body,
                false,
                &generic_env(&function.type_params),
                &mut ctx.closures,
                &mut boxed,
            )?;
        }
    }
    for class in &program.classes {
        ctx.planned_classes.insert(class.name.clone());
        if let Some(constructor) = &class.constructor
            && let Some(body) = &constructor.body
        {
            plan_closures(
                &format!("class:{}:new", class.name),
                &constructor.params,
                body,
                true,
                &generic_env(&class.type_params),
                &mut ctx.closures,
                &mut boxed,
            )?;
        }
        for method in &class.methods {
            if let Some(body) = &method.body {
                plan_closures(
                    &format!("class:{}:{}", class.name, method.name),
                    &method.params,
                    body,
                    true,
                    &generic_env(&class.type_params),
                    &mut ctx.closures,
                    &mut boxed,
                )?;
            }
        }
    }

    register_closure_signatures(&mut ctx, &types)?;

    ctx.register_imports(program, sdk, &types)?;

    for function in &program.functions {
        if !function.type_params.is_empty() {
            continue;
        }
        let info = ctx.functions[&function.name].clone();
        let body = function
            .body
            .as_ref()
            .ok_or_else(|| Error::new(function.span, "missing function body"))?;
        let boxed = boxed
            .get(&format!("fn:{}", function.name))
            .cloned()
            .unwrap_or_default();
        let (code, index) = {
            let mut compiler = FnCompiler::new(
                &mut ctx,
                sdk,
                &types,
                info.ret.clone(),
                boxed,
                generic_env(&function.type_params),
                0,
                function.is_async,
            );
            compiler.compile_parameters(&function.params)?;
            compiler.compile_block(body)?;
            compiler.emit_default_return(function.span)?;
            (compiler.asm.finish().0, info.index)
        };
        ctx.builder.code(index, code);
    }

    compile_classes(&mut ctx, program, sdk, &types, &mut boxed)?;
    compile_closures(&mut ctx, sdk, &types, &boxed)?;
    compile_thunks(&mut ctx, &types)?;
    loop {
        compile_specializations(&mut ctx, sdk, &types, &mut boxed)?;
        compile_classes(&mut ctx, program, sdk, &types, &mut boxed)?;
        compile_closures(&mut ctx, sdk, &types, &boxed)?;
        compile_thunks(&mut ctx, &types)?;
        if ctx.pending_specializations.is_empty() && ctx.pending_classes.is_empty() {
            break;
        }
    }

    let data = std::mem::take(&mut ctx.data).finish();
    let initial_pages = data.len().div_ceil(PAGE_SIZE).max(1) as u32;
    let max_pages = initial_pages.max(4);
    ctx.builder.memory(initial_pages, max_pages);
    ctx.builder.managed_heap();
    ctx.builder.data(data);

    let mut exports = Vec::new();
    for function in &program.functions {
        if !function.exported {
            continue;
        }
        if function.type_params.is_empty() {
            let info = ctx.functions.get(&function.name).ok_or_else(|| {
                Error::new(
                    function.span,
                    format!("missing function '{}'", function.name),
                )
            })?;
            ctx.builder.export(&function.name, info.index);
            exports.push(function.name.clone());
            continue;
        }
        let prefix = format!("{}<", function.name);
        let specializations: Vec<String> = ctx
            .functions
            .keys()
            .filter(|name| name.starts_with(&prefix) && name.ends_with('>'))
            .cloned()
            .collect();
        if specializations.is_empty() {
            return Err(Error::new(
                function.span,
                format!(
                    "exported generic function '{}' has no concrete instantiation; call it with concrete type arguments",
                    function.name
                ),
            ));
        }
        for specialization in &specializations {
            ctx.builder
                .export(specialization, ctx.functions[specialization].index);
            exports.push(specialization.clone());
        }
    }

    let mut permissions = BTreeSet::new();
    for import in &ctx.imports.entries {
        if let Some(permission) = import.permission {
            permissions.insert(permission.to_string());
        }
    }

    Ok(CompiledModule {
        module: ctx.builder.build(),
        exports,
        permissions: permissions.into_iter().collect(),
    })
}

fn generic_env(params: &[String]) -> BTreeMap<String, Ty> {
    params
        .iter()
        .map(|param| (param.clone(), Ty::Any))
        .collect()
}

fn resolve_params(
    types: &TypeTable,
    params: &[Param],
    env: &BTreeMap<String, Ty>,
) -> Result<Vec<Ty>, Error> {
    params
        .iter()
        .map(|param| {
            let declared = types.resolve_with(&param.ty, env)?;
            let ty = if param.rest {
                match declared {
                    Ty::Array(_) => declared,
                    other => Ty::Array(Box::new(other)),
                }
            } else {
                declared
            };
            Ok(ty)
        })
        .collect()
}

fn required_params(params: &[Param]) -> usize {
    params
        .iter()
        .take_while(|param| !param.rest && param.default.is_none())
        .count()
}

fn register_enums(
    ctx: &mut ModuleContext,
    program: &Program,
    types: &TypeTable,
) -> Result<(), Error> {
    for enumeration in &program.enums {
        let all_simple = enumeration
            .variants
            .iter()
            .all(|variant| variant.payload.is_empty());
        let mut variants = BTreeMap::new();
        for (ordinal, variant) in enumeration.variants.iter().enumerate() {
            let payload = variant
                .payload
                .iter()
                .map(|ty| types.resolve(ty))
                .collect::<Result<Vec<_>, _>>()?;
            variants.insert(
                variant.name.clone(),
                VariantInfo {
                    ordinal: ordinal as i32,
                    payload,
                },
            );
        }
        ctx.enums.insert(
            enumeration.name.clone(),
            EnumInfo {
                name: enumeration.name.clone(),
                variants,
                all_simple,
            },
        );
    }
    Ok(())
}

fn register_classes(
    ctx: &mut ModuleContext,
    program: &Program,
    types: &TypeTable,
) -> Result<(), Error> {
    let mut pending: Vec<&ClassDecl> = program.classes.iter().collect();
    let mut built: BTreeSet<String> = BTreeSet::new();
    while !pending.is_empty() {
        let mut progress = false;
        let mut index = 0;
        while index < pending.len() {
            let class = pending[index];
            let ready = class
                .base
                .as_ref()
                .map(|base| {
                    built.contains(base)
                        || types
                            .class(base)
                            .map(|decl| !decl.type_params.is_empty())
                            .unwrap_or(false)
                })
                .unwrap_or(true);
            if !ready {
                index += 1;
                continue;
            }
            if class.type_params.is_empty() {
                build_class(
                    ctx,
                    class,
                    types,
                    &class.name,
                    &generic_env(&class.type_params),
                    true,
                )?;
            }
            built.insert(class.name.clone());
            pending.remove(index);
            progress = true;
        }
        if !progress {
            return Err(Error::plain("cyclic class inheritance"));
        }
    }
    Ok(())
}

type BaseClassInfo = (String, String, BTreeMap<String, Ty>);

fn class_base_info(
    types: &TypeTable,
    class: &ClassDecl,
    env: &BTreeMap<String, Ty>,
) -> Result<Option<BaseClassInfo>, Error> {
    let Some(base_name) = &class.base else {
        return Ok(None);
    };
    let Some(base_class) = types.class(base_name) else {
        return Ok(Some((
            base_name.clone(),
            base_name.clone(),
            BTreeMap::new(),
        )));
    };
    if base_class.type_params.is_empty() {
        return Ok(Some((
            base_name.clone(),
            base_name.clone(),
            BTreeMap::new(),
        )));
    }
    let mut base_env = BTreeMap::new();
    let args = if class.base_args.is_empty() {
        if class.type_params.len() < base_class.type_params.len() {
            return Err(Error::new(
                class.span,
                format!(
                    "generic base class '{}' needs explicit type arguments",
                    base_name
                ),
            ));
        }
        let mut args = Vec::new();
        for (index, param) in base_class.type_params.iter().enumerate() {
            let arg = if let Some(value) = env.get(param) {
                value.clone()
            } else if let Some(derived_param) = class.type_params.get(index) {
                env.get(derived_param)
                    .cloned()
                    .unwrap_or_else(|| Ty::Named(derived_param.clone()))
            } else {
                return Err(Error::new(
                    class.span,
                    format!(
                        "generic base class '{}' needs explicit type arguments",
                        base_name
                    ),
                ));
            };
            args.push(arg);
        }
        args
    } else {
        class
            .base_args
            .iter()
            .map(|ty| types.resolve_with(ty, env))
            .collect::<Result<Vec<_>, _>>()?
    };
    if args.len() != base_class.type_params.len() {
        return Err(Error::new(
            class.span,
            format!(
                "base class '{}' needs {} type arguments, got {}",
                base_name,
                base_class.type_params.len(),
                args.len()
            ),
        ));
    }
    for (param, arg) in base_class.type_params.iter().zip(&args) {
        base_env.insert(param.clone(), arg.clone());
    }
    let runtime = match types.specialize_class(base_name, &args)? {
        Ty::Class(name) => name,
        other => other.name(),
    };
    Ok(Some((base_name.clone(), runtime, base_env)))
}

fn renumber_class_closures(class: &mut ClassDecl, next: &mut usize) {
    if let Some(constructor) = &mut class.constructor {
        renumber_closures(constructor, next);
    }
    for method in &mut class.methods {
        renumber_closures(method, next);
    }
}

fn build_class(
    ctx: &mut ModuleContext,
    class: &ClassDecl,
    types: &TypeTable,
    runtime_name: &str,
    env: &BTreeMap<String, Ty>,
    compile_later: bool,
) -> Result<(), Error> {
    let fields = types
        .class_fields(&class.name)
        .ok_or_else(|| Error::new(class.span, format!("unknown class '{}'", class.name)))?
        .iter()
        .map(|field| {
            Ok(Field {
                name: field.name.clone(),
                ty: types.resolve_with(&field.ty, env)?,
                optional: false,
                readonly: field.readonly,
                span: field.span,
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;

    let (new_params, new_required, new_rest) = if let Some(constructor) = &class.constructor {
        (
            resolve_params(types, &constructor.params, env)?,
            required_params(&constructor.params),
            constructor
                .params
                .last()
                .map(|param| param.rest)
                .unwrap_or(false),
        )
    } else {
        (Vec::new(), 0, false)
    };
    let new_signature = ctx
        .builder
        .type_function(&avm_types(&new_params), Some(Type::AnyRef));
    let new_function = ctx.builder.function(new_signature, REGISTER_COUNT);

    let base_info = class_base_info(types, class, env)?;
    if let Some((base_source, base_runtime, base_env)) = &base_info
        && !ctx.classes.contains_key(base_runtime)
    {
        let mut base_decl = ctx
            .class_decls
            .get(base_source)
            .cloned()
            .ok_or_else(|| Error::plain(format!("unknown class '{base_source}'")))?;
        let mut next = ctx.next_closure_id;
        renumber_class_closures(&mut base_decl, &mut next);
        ctx.next_closure_id = next;
        build_class(ctx, &base_decl, types, base_runtime, base_env, true)?;
    }

    let mut methods = BTreeMap::new();
    let mut readonly = BTreeSet::new();
    let mut defaults = BTreeMap::new();
    if let Some((_, base_runtime, _)) = &base_info
        && let Some(info) = ctx.classes.get(base_runtime)
    {
        methods = info.methods.clone();
        readonly = info.readonly.clone();
        defaults = info.defaults.clone();
    }
    for field in &class.fields {
        if field.readonly {
            readonly.insert(field.name.clone());
        }
        if let Some(default) = &field.default {
            defaults.insert(field.name.clone(), default.clone());
        }
    }
    for interface in &class.implements {
        let interface_ty = types.resolve_with(interface, env)?;
        types
            .assignable(&Ty::Object(fields.clone()), &interface_ty)
            .map_err(|reason| {
                Error::new(
                    class.span,
                    format!(
                        "class '{}' does not implement {}: {reason}",
                        class.name,
                        interface_ty.name()
                    ),
                )
            })?;
    }
    for method in &class.methods {
        let params = resolve_params(types, &method.params, env)?;
        let ret = types.resolve_with(&method.ret, env)?;
        let mut signature_params = vec![Ty::Class(runtime_name.to_string())];
        signature_params.extend(params.clone());
        let signature = ctx
            .builder
            .type_function(&avm_types(&signature_params), avm_result(&ret));
        let index = ctx.builder.function(signature, REGISTER_COUNT);
        methods.insert(
            method.name.clone(),
            MethodInfo {
                index,
                params,
                required: required_params(&method.params),
                rest: method
                    .params
                    .last()
                    .map(|param| param.rest)
                    .unwrap_or(false),
                ret,
            },
        );
    }

    ctx.classes.insert(
        runtime_name.to_string(),
        ClassInfo {
            name: runtime_name.to_string(),
            decl: class.clone(),
            env: env.clone(),
            fields,
            defaults,
            readonly,
            base: base_info.as_ref().map(|(_, runtime, _)| runtime.clone()),
            constructor: class.constructor.clone(),
            new_function,
            new_params,
            new_required,
            new_rest,
            methods,
        },
    );
    if compile_later {
        ctx.pending_classes.push(runtime_name.to_string());
    }
    Ok(())
}

fn register_closure_signatures(ctx: &mut ModuleContext, types: &TypeTable) -> Result<(), Error> {
    let ids: Vec<usize> = ctx
        .closures
        .iter()
        .filter(|(_, info)| !info.registered)
        .map(|(id, _)| *id)
        .collect();
    for id in ids {
        let info = ctx.closures[&id].clone();
        let params = resolve_params(types, &info.params, &info.env)?;
        let ret = if info.ret == Ty::Any {
            Ty::Any
        } else {
            types.resolve_with(&info.ret, &info.env)?
        };
        let mut signature_params = vec![Ty::Array(Box::new(Ty::Any))];
        if info.dynamic_this {
            signature_params.push(Ty::Any);
        }
        signature_params.extend(params);
        let signature = ctx
            .builder
            .type_function(&avm_types(&signature_params), avm_result(&ret));
        let index = ctx.builder.function(signature, REGISTER_COUNT);
        if let Some(info) = ctx.closures.get_mut(&id) {
            info.function_index = index;
            info.registered = true;
        }
    }
    Ok(())
}

fn compile_classes(
    ctx: &mut ModuleContext,
    _program: &Program,
    sdk: &Sdk,
    types: &TypeTable,
    boxed: &mut BTreeMap<String, BTreeSet<String>>,
) -> Result<(), Error> {
    while let Some(runtime_name) = ctx.pending_classes.pop() {
        if ctx.compiled_classes.contains(&runtime_name) {
            continue;
        }
        let Some(info) = ctx.classes.get(&runtime_name).cloned() else {
            continue;
        };
        let class = info.decl.clone();
        if !ctx.planned_classes.contains(&runtime_name) {
            if let Some(constructor) = &class.constructor
                && let Some(body) = &constructor.body
            {
                plan_closures(
                    &format!("class:{runtime_name}:new"),
                    &constructor.params,
                    body,
                    true,
                    &info.env,
                    &mut ctx.closures,
                    boxed,
                )?;
            }
            for method in &class.methods {
                if let Some(body) = &method.body {
                    plan_closures(
                        &format!("class:{runtime_name}:{}", method.name),
                        &method.params,
                        body,
                        true,
                        &info.env,
                        &mut ctx.closures,
                        boxed,
                    )?;
                }
            }
            ctx.planned_classes.insert(runtime_name.clone());
            register_closure_signatures(ctx, types)?;
            compile_closures(ctx, sdk, types, boxed)?;
        }

        let key = format!("class:{runtime_name}:new");
        let boxed_names = boxed.get(&key).cloned().unwrap_or_default();
        let (code, index) = {
            let mut compiler = FnCompiler::new(
                ctx,
                sdk,
                types,
                Ty::Class(runtime_name.clone()),
                boxed_names,
                info.env.clone(),
                0,
                false,
            );
            compiler.compile_class_new(&info, &class)?;
            (compiler.asm.finish().0, info.new_function)
        };
        ctx.builder.code(index, code);

        for method in &class.methods {
            let method_info = info.methods[&method.name].clone();
            let key = format!("class:{runtime_name}:{}", method.name);
            let boxed_names = boxed.get(&key).cloned().unwrap_or_default();
            let (code, index) = {
                let mut compiler = FnCompiler::new(
                    ctx,
                    sdk,
                    types,
                    method_info.ret.clone(),
                    boxed_names,
                    info.env.clone(),
                    1,
                    method.is_async,
                );
                compiler.compile_method(&method_info, method, &runtime_name)?;
                (compiler.asm.finish().0, method_info.index)
            };
            ctx.builder.code(index, code);
        }
        ctx.compiled_classes.insert(runtime_name);
    }
    Ok(())
}

fn compile_closures(
    ctx: &mut ModuleContext,
    sdk: &Sdk,
    types: &TypeTable,
    boxed: &BTreeMap<String, BTreeSet<String>>,
) -> Result<(), Error> {
    loop {
        let parents = closure_parents(&ctx.closures);
        let available = |id: &usize| {
            parents
                .get(id)
                .map(|parent| {
                    ctx.closures
                        .get(parent)
                        .map(|info| info.compiled)
                        .unwrap_or(true)
                })
                .unwrap_or(true)
        };
        let pending: Vec<usize> = ctx
            .closures
            .iter()
            .filter(|(id, info)| !info.compiled && !info.capture_types.is_empty() && available(id))
            .map(|(id, _)| *id)
            .collect();
        // Closures with no captures are ready immediately too.
        let mut ready = pending;
        if ready.is_empty() {
            ready = ctx
                .closures
                .iter()
                .filter(|(id, info)| !info.compiled && available(id))
                .map(|(id, _)| *id)
                .collect();
        }
        if ready.is_empty() {
            break;
        }
        for id in ready {
            let info = ctx.closures[&id].clone();
            if info.compiled {
                continue;
            }
            let key = format!("closure:{id}");
            let boxed_names = boxed.get(&key).cloned().unwrap_or_default();
            let (code, index) = {
                let mut compiler = FnCompiler::new(
                    ctx,
                    sdk,
                    types,
                    if info.ret == Ty::Any {
                        Ty::Any
                    } else {
                        types.resolve_with(&info.ret, &info.env)?
                    },
                    boxed_names,
                    info.env.clone(),
                    if info.dynamic_this { 2 } else { 1 },
                    info.is_async,
                );
                compiler.compile_closure(&info)?;
                (compiler.asm.finish().0, info.function_index)
            };
            ctx.builder.code(index, code);
            if let Some(info) = ctx.closures.get_mut(&id) {
                info.compiled = true;
            }
        }
    }
    Ok(())
}

fn compile_specializations(
    ctx: &mut ModuleContext,
    sdk: &Sdk,
    types: &TypeTable,
    boxed: &mut BTreeMap<String, BTreeSet<String>>,
) -> Result<(), Error> {
    while let Some(key) = ctx.pending_specializations.pop() {
        if ctx.compiled_specializations.contains(&key) {
            continue;
        }
        let Some(decl) = ctx.specialization_decls.get(&key).cloned() else {
            continue;
        };
        let env = ctx
            .specialization_envs
            .get(&key)
            .cloned()
            .unwrap_or_default();
        let info = ctx.functions[&key].clone();
        let body = decl
            .body
            .as_ref()
            .ok_or_else(|| Error::new(decl.span, "generic function needs a body"))?;
        let plan_key = format!("spec:{key}");
        plan_closures(
            &plan_key,
            &decl.params,
            body,
            false,
            &env,
            &mut ctx.closures,
            boxed,
        )?;
        register_closure_signatures(ctx, types)?;
        compile_closures(ctx, sdk, types, boxed)?;
        let boxed_names = boxed.get(&plan_key).cloned().unwrap_or_default();
        let (code, index) = {
            let mut compiler = FnCompiler::new(
                ctx,
                sdk,
                types,
                info.ret.clone(),
                boxed_names,
                env,
                0,
                decl.is_async,
            );
            compiler.compile_parameters(&decl.params)?;
            compiler.compile_block(body)?;
            compiler.emit_default_return(decl.span)?;
            (compiler.asm.finish().0, info.index)
        };
        ctx.builder.code(index, code);
        ctx.compiled_specializations.insert(key);
    }
    Ok(())
}

fn compile_thunks(ctx: &mut ModuleContext, types: &TypeTable) -> Result<(), Error> {
    let thunks = std::mem::take(&mut ctx.thunks);
    for thunk in thunks {
        let mut asm = Assembler::new();
        for index in 0..thunk.params.len() {
            asm.reg(Op::Mov, (index + 1) as u8, index as u8);
        }
        asm.call_import(thunk.import as u32, thunk.params.len() as u8);
        if thunk.ret.is_unit() {
            asm.ret();
        } else {
            asm.reg(Op::Mov, 0, 0);
            asm.ret();
        }
        let code = asm.finish().0;
        ctx.builder.code(thunk.index, code);
        let _ = types;
    }
    Ok(())
}

// ---- closure planning ---------------------------------------------------

fn plan_closures(
    key: &str,
    params: &[Param],
    body: &Block,
    has_this: bool,
    env: &BTreeMap<String, Ty>,
    closures: &mut BTreeMap<usize, ClosureInfo>,
    boxed: &mut BTreeMap<String, BTreeSet<String>>,
) -> Result<(), Error> {
    let before: BTreeSet<usize> = closures.keys().copied().collect();
    let mut scopes = Vec::new();
    let mut root = BTreeSet::new();
    if has_this {
        root.insert("this".to_string());
    }
    for param in params {
        pattern_names(&param.pattern, &mut root);
    }
    scopes.push(root);
    free_block(body, &mut scopes, closures, boxed, key);
    for (id, info) in closures.iter_mut() {
        if !before.contains(id) {
            info.env = env.clone();
        }
    }
    Ok(())
}

fn pattern_names(pattern: &Pattern, out: &mut BTreeSet<String>) {
    match pattern {
        Pattern::Name(name, _) => {
            out.insert(name.clone());
        }
        Pattern::Default { pattern, .. } => pattern_names(pattern, out),
        Pattern::Object { fields, rest, .. } => {
            for (_, pattern, _) in fields {
                pattern_names(pattern, out);
            }
            if let Some(rest) = rest {
                pattern_names(rest, out);
            }
        }
        Pattern::Array { elements, rest, .. } => {
            for pattern in elements {
                pattern_names(pattern, out);
            }
            if let Some(rest) = rest {
                pattern_names(rest, out);
            }
        }
    }
}

fn bound_in(scopes: &[BTreeSet<String>], name: &str) -> bool {
    scopes.iter().rev().any(|scope| scope.contains(name))
}

fn free_block(
    block: &Block,
    scopes: &mut Vec<BTreeSet<String>>,
    closures: &mut BTreeMap<usize, ClosureInfo>,
    boxed: &mut BTreeMap<String, BTreeSet<String>>,
    key: &str,
) -> BTreeSet<String> {
    scopes.push(BTreeSet::new());
    let mut free = BTreeSet::new();
    for statement in &block.statements {
        free.extend(free_stmt(statement, scopes, closures, boxed, key));
    }
    scopes.pop();
    free
}

fn free_stmt(
    statement: &Stmt,
    scopes: &mut Vec<BTreeSet<String>>,
    closures: &mut BTreeMap<usize, ClosureInfo>,
    boxed: &mut BTreeMap<String, BTreeSet<String>>,
    key: &str,
) -> BTreeSet<String> {
    let mut free = BTreeSet::new();
    match statement {
        Stmt::Let { pattern, value, .. } => {
            free.extend(free_expr(value, scopes, closures, boxed, key));
            let mut names = BTreeSet::new();
            pattern_names(pattern, &mut names);
            if let Some(scope) = scopes.last_mut() {
                scope.extend(names);
            }
        }
        Stmt::Assign { target, value, .. } => {
            free.extend(free_expr(target, scopes, closures, boxed, key));
            free.extend(free_expr(value, scopes, closures, boxed, key));
        }
        Stmt::CompoundAssign { target, value, .. } => {
            free.extend(free_expr(target, scopes, closures, boxed, key));
            free.extend(free_expr(value, scopes, closures, boxed, key));
        }
        Stmt::Expr(expression) => {
            free.extend(free_expr(expression, scopes, closures, boxed, key));
        }
        Stmt::If {
            condition,
            then_block,
            else_block,
            ..
        } => {
            free.extend(free_expr(condition, scopes, closures, boxed, key));
            free.extend(free_block(then_block, scopes, closures, boxed, key));
            if let Some(else_block) = else_block {
                free.extend(free_block(else_block, scopes, closures, boxed, key));
            }
        }
        Stmt::While {
            condition, body, ..
        } => {
            scopes.push(BTreeSet::new());
            free.extend(free_expr(condition, scopes, closures, boxed, key));
            free.extend(free_block(body, scopes, closures, boxed, key));
            scopes.pop();
        }
        Stmt::DoWhile {
            body, condition, ..
        } => {
            scopes.push(BTreeSet::new());
            free.extend(free_block(body, scopes, closures, boxed, key));
            free.extend(free_expr(condition, scopes, closures, boxed, key));
            scopes.pop();
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
            ..
        } => {
            scopes.push(BTreeSet::new());
            if let Some(init) = init {
                free.extend(free_stmt(init, scopes, closures, boxed, key));
            }
            if let Some(condition) = condition {
                free.extend(free_expr(condition, scopes, closures, boxed, key));
            }
            if let Some(update) = update {
                free.extend(free_stmt(update, scopes, closures, boxed, key));
            }
            free.extend(free_block(body, scopes, closures, boxed, key));
            scopes.pop();
        }
        Stmt::ForOf {
            pattern,
            iterable,
            body,
            ..
        } => {
            scopes.push(BTreeSet::new());
            free.extend(free_expr(iterable, scopes, closures, boxed, key));
            let mut names = BTreeSet::new();
            pattern_names(pattern, &mut names);
            if let Some(scope) = scopes.last_mut() {
                scope.extend(names);
            }
            free.extend(free_block(body, scopes, closures, boxed, key));
            scopes.pop();
        }
        Stmt::ForIn {
            pattern,
            object,
            body,
            ..
        } => {
            scopes.push(BTreeSet::new());
            free.extend(free_expr(object, scopes, closures, boxed, key));
            let mut names = BTreeSet::new();
            pattern_names(pattern, &mut names);
            if let Some(scope) = scopes.last_mut() {
                scope.extend(names);
            }
            free.extend(free_block(body, scopes, closures, boxed, key));
            scopes.pop();
        }
        Stmt::Labeled { statement, .. } => {
            free.extend(free_stmt(statement, scopes, closures, boxed, key));
        }
        Stmt::Switch {
            value,
            cases,
            default,
            ..
        } => {
            free.extend(free_expr(value, scopes, closures, boxed, key));
            for case in cases {
                free.extend(free_expr(&case.value, scopes, closures, boxed, key));
                free.extend(free_block(&case.body, scopes, closures, boxed, key));
            }
            if let Some(default) = default {
                free.extend(free_block(default, scopes, closures, boxed, key));
            }
        }
        Stmt::Return { value, .. } => {
            if let Some(value) = value {
                free.extend(free_expr(value, scopes, closures, boxed, key));
            }
        }
        Stmt::Throw { value, .. } => {
            free.extend(free_expr(value, scopes, closures, boxed, key));
        }
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            free.extend(free_block(body, scopes, closures, boxed, key));
            if let Some(catch) = catch {
                scopes.push(BTreeSet::new());
                let mut names = BTreeSet::new();
                pattern_names(&catch.pattern, &mut names);
                if let Some(scope) = scopes.last_mut() {
                    scope.extend(names);
                }
                free.extend(free_block(&catch.body, scopes, closures, boxed, key));
                scopes.pop();
            }
            if let Some(finally) = finally {
                free.extend(free_block(finally, scopes, closures, boxed, key));
            }
        }
        Stmt::With { object, body, .. } => {
            free.extend(free_expr(object, scopes, closures, boxed, key));
            free.extend(free_block(body, scopes, closures, boxed, key));
        }
        Stmt::Break { .. } | Stmt::Continue { .. } => {}
    }
    free
}

fn free_expr(
    expression: &Expr,
    scopes: &mut Vec<BTreeSet<String>>,
    closures: &mut BTreeMap<usize, ClosureInfo>,
    boxed: &mut BTreeMap<String, BTreeSet<String>>,
    key: &str,
) -> BTreeSet<String> {
    let mut free = BTreeSet::new();
    match expression {
        Expr::Var(name, _) => {
            free.insert(name.clone());
        }
        Expr::Template(parts, _) => {
            for part in parts {
                if let TemplatePart::Expr(expression) = part {
                    free.extend(free_expr(expression, scopes, closures, boxed, key));
                }
            }
        }
        Expr::Array(entries, _) => {
            for entry in entries {
                match entry {
                    ArrayEntry::Value(expression) | ArrayEntry::Spread(expression, _) => {
                        free.extend(free_expr(expression, scopes, closures, boxed, key));
                    }
                }
            }
        }
        Expr::Object(entries, _) => {
            for entry in entries {
                match entry {
                    ObjectEntry::Field { value, .. } | ObjectEntry::Spread { value, .. } => {
                        free.extend(free_expr(value, scopes, closures, boxed, key));
                    }
                }
            }
        }
        Expr::Member { object, .. } | Expr::OptionalMember { object, .. } => {
            free.extend(free_expr(object, scopes, closures, boxed, key));
        }
        Expr::Index { object, index, .. } | Expr::OptionalIndex { object, index, .. } => {
            free.extend(free_expr(object, scopes, closures, boxed, key));
            free.extend(free_expr(index, scopes, closures, boxed, key));
        }
        Expr::Call { callee, args, .. } => {
            free.extend(free_expr(callee, scopes, closures, boxed, key));
            for arg in args {
                match arg {
                    CallArg::Value(expression) | CallArg::Spread(expression, _) => {
                        free.extend(free_expr(expression, scopes, closures, boxed, key));
                    }
                }
            }
        }
        Expr::New { callee, args, .. } => {
            free.extend(free_expr(callee, scopes, closures, boxed, key));
            for arg in args {
                match arg {
                    CallArg::Value(expression) | CallArg::Spread(expression, _) => {
                        free.extend(free_expr(expression, scopes, closures, boxed, key));
                    }
                }
            }
        }
        Expr::Ternary {
            condition,
            then_value,
            else_value,
            ..
        } => {
            free.extend(free_expr(condition, scopes, closures, boxed, key));
            free.extend(free_expr(then_value, scopes, closures, boxed, key));
            free.extend(free_expr(else_value, scopes, closures, boxed, key));
        }
        Expr::Closure {
            id,
            params,
            body,
            ret,
            is_async,
            dynamic_this,
            this_ty,
            ..
        } => {
            let mut inner = Vec::new();
            let mut root = BTreeSet::new();
            for param in params {
                pattern_names(&param.pattern, &mut root);
            }
            inner.push(root);
            let closure_key = format!("closure:{id}");
            let inner_free = free_block(body, &mut inner, closures, boxed, &closure_key);
            let captures: Vec<String> = inner_free
                .iter()
                .filter(|name| bound_in(scopes, name))
                .cloned()
                .collect();
            if let Some(set) = boxed.get_mut(key) {
                set.extend(captures.iter().cloned());
            } else {
                boxed.insert(key.to_string(), captures.iter().cloned().collect());
            }
            closures.insert(
                *id,
                ClosureInfo {
                    function_index: 0,
                    params: params.clone(),
                    ret: ret.clone(),
                    body: body.clone(),
                    is_async: *is_async,
                    dynamic_this: *dynamic_this,
                    this_ty: this_ty.clone(),
                    captures: captures.clone(),
                    capture_types: BTreeMap::new(),
                    with_captures: Vec::new(),
                    env: BTreeMap::new(),
                    compiled: false,
                    registered: false,
                },
            );
            free.extend(captures);
        }
        Expr::Await { value, .. } | Expr::NonNull { value, .. } => {
            free.extend(free_expr(value, scopes, closures, boxed, key));
        }
        Expr::Delete { target, .. } => {
            free.extend(free_expr(target, scopes, closures, boxed, key));
        }
        Expr::Unary { value, .. } => {
            free.extend(free_expr(value, scopes, closures, boxed, key));
        }
        Expr::Update { target, .. } => {
            free.extend(free_expr(target, scopes, closures, boxed, key));
        }
        Expr::Binary { left, right, .. } => {
            free.extend(free_expr(left, scopes, closures, boxed, key));
            free.extend(free_expr(right, scopes, closures, boxed, key));
        }
        Expr::JsxTag { .. }
        | Expr::Int(..)
        | Expr::Long(..)
        | Expr::Float(..)
        | Expr::Bool(..)
        | Expr::Str(..)
        | Expr::Null(..)
        | Expr::Undefined(..) => {}
    }
    free
}

// ---- module context -----------------------------------------------------

struct ModuleContext {
    builder: ModuleBuilder,
    imports: ImportTable,
    data: DataPool,
    structs: BTreeMap<usize, u32>,
    closures: BTreeMap<usize, ClosureInfo>,
    classes: BTreeMap<String, ClassInfo>,
    class_decls: BTreeMap<String, ClassDecl>,
    pending_classes: Vec<String>,
    compiled_classes: BTreeSet<String>,
    planned_classes: BTreeSet<String>,
    enums: BTreeMap<String, EnumInfo>,
    thunks: Vec<ThunkInfo>,
    import_thunks: BTreeMap<usize, u32>,
    namespaces: BTreeSet<String>,
    functions: BTreeMap<String, FunctionInfo>,
    generic_functions: BTreeMap<String, Function>,
    pending_specializations: Vec<String>,
    specialization_envs: BTreeMap<String, BTreeMap<String, Ty>>,
    specialization_decls: BTreeMap<String, Function>,
    compiled_specializations: BTreeSet<String>,
    next_closure_id: usize,
}

impl ModuleContext {
    fn register_imports(
        &mut self,
        program: &Program,
        sdk: &Sdk,
        types: &TypeTable,
    ) -> Result<(), Error> {
        let ModuleContext {
            builder, imports, ..
        } = self;
        imports.register_program(builder, sdk, types, program)
    }

    #[allow(dead_code)]
    fn resolve_call(
        &mut self,
        sdk: &Sdk,
        types: &TypeTable,
        functions: &BTreeMap<String, FunctionInfo>,
        callee: &Expr,
    ) -> Result<CallTarget, Error> {
        let ModuleContext {
            builder, imports, ..
        } = self;
        imports.resolve_call(builder, sdk, types, functions, callee)
    }

    fn struct_type(&mut self, fields: usize) -> Result<u32, Error> {
        if fields > 63 {
            return Err(Error::plain(format!(
                "an object has {fields} fields; AVM1 supports at most 63"
            )));
        }
        if let Some(index) = self.structs.get(&fields) {
            return Ok(*index);
        }
        let index = self.builder.type_struct(&vec![Type::AnyRef; fields]);
        self.structs.insert(fields, index);
        Ok(index)
    }

    fn import_thunk(&mut self, types: &TypeTable, index: usize) -> u32 {
        if let Some(existing) = self.import_thunks.get(&index) {
            return *existing;
        }
        let entry = self.imports.entry(index).clone();
        let signature = self
            .builder
            .type_function(&avm_types(&entry.params), avm_result(&entry.ret));
        let thunk_index = self.builder.function(signature, REGISTER_COUNT);
        self.import_thunks.insert(index, thunk_index);
        self.thunks.push(ThunkInfo {
            index: thunk_index,
            params: entry.params,
            ret: entry.ret,
            import: index,
        });
        let _ = types;
        thunk_index
    }
}

#[derive(Default)]
struct ImportTable {
    named: BTreeMap<String, usize>,
    namespaces: BTreeMap<String, String>,
    user_namespaces: BTreeSet<String>,
    by_key: BTreeMap<(String, String), usize>,
    linker: BTreeMap<String, usize>,
    entries: Vec<ResolvedImport>,
}

impl ImportTable {
    fn register_program(
        &mut self,
        builder: &mut ModuleBuilder,
        sdk: &Sdk,
        types: &TypeTable,
        program: &Program,
    ) -> Result<(), Error> {
        for import in &program.imports {
            if import.module == "@user" {
                if let Some(namespace) = &import.namespace {
                    self.user_namespaces.insert(namespace.clone());
                }
                continue;
            }
            if import.module.starts_with("./") || import.module.starts_with("../") {
                if let Some(namespace) = &import.namespace {
                    self.user_namespaces.insert(namespace.clone());
                }
                continue;
            }
            let interface = sdk.interface(&import.module).ok_or_else(|| {
                Error::new(
                    import.span,
                    format!("unknown SDK module '{}'", import.module),
                )
            })?;
            if let Some(namespace) = &import.namespace {
                self.namespaces
                    .insert(namespace.clone(), import.module.clone());
            }
            for name in &import.names {
                let function = interface.functions.get(&name.imported).ok_or_else(|| {
                    Error::new(
                        import.span,
                        format!(
                            "module '{}' has no function '{}'; run `juno sdk` to list the API",
                            import.module, name.imported
                        ),
                    )
                })?;
                let (params, ret, permission) =
                    resolve_sdk_function(interface, function, types, import.span)?;
                let entry = ResolvedImport {
                    interface: interface.interface.clone(),
                    method: function.name.clone(),
                    params,
                    ret,
                    permission,
                };
                let index = self.add(builder, entry)?;
                if self.named.insert(name.local.clone(), index).is_some() {
                    return Err(Error::new(
                        name.span,
                        format!("duplicate imported name '{}'", name.local),
                    ));
                }
            }
        }
        Ok(())
    }

    fn add(&mut self, builder: &mut ModuleBuilder, import: ResolvedImport) -> Result<usize, Error> {
        let key = (import.interface.clone(), import.method.clone());
        if let Some(index) = self.by_key.get(&key) {
            let existing = &self.entries[*index];
            if existing.params != import.params || existing.ret != import.ret {
                return Err(Error::plain(format!(
                    "host import {}::{} has conflicting signatures",
                    import.interface, import.method
                )));
            }
            return Ok(*index);
        }
        let signature = builder.type_function(&avm_types(&import.params), avm_result(&import.ret));
        let index = builder.import(&import.interface, &import.method, signature, 1) as usize;
        self.entries.push(import);
        self.by_key.insert(key, index);
        Ok(index)
    }

    #[allow(dead_code)]
    fn resolve_call(
        &mut self,
        builder: &mut ModuleBuilder,
        sdk: &Sdk,
        types: &TypeTable,
        functions: &BTreeMap<String, FunctionInfo>,
        callee: &Expr,
    ) -> Result<CallTarget, Error> {
        let span = callee.span();
        let path =
            callee_path(callee).ok_or_else(|| Error::new(span, "unsupported call target"))?;
        match path.as_slice() {
            [name] => {
                if functions.contains_key(name) {
                    return Ok(CallTarget::Local(functions[name].clone()));
                }
                if let Some(index) = self.named.get(name) {
                    return Ok(CallTarget::Import(*index));
                }
                if let Some(index) = self.linker.get(name) {
                    return Ok(CallTarget::Import(*index));
                }
                if abi::resolve_linker(name).is_some() {
                    let index = self.add_linker(builder, name)?;
                    return Ok(CallTarget::Import(index));
                }
                Err(Error::new(span, format!("unknown function '{name}'")))
            }
            [namespace, method] => {
                if let Some(module) = self.namespaces.get(namespace).cloned() {
                    let index =
                        self.resolve_interface_call(builder, sdk, types, &module, method, span)?;
                    return Ok(CallTarget::Import(index));
                }
                let full = format!("{namespace}.{method}");
                if let Some(index) = self.linker.get(&full) {
                    return Ok(CallTarget::Import(*index));
                }
                if abi::resolve_linker(&full).is_some() {
                    let index = self.add_linker(builder, &full)?;
                    return Ok(CallTarget::Import(index));
                }
                Err(Error::new(
                    span,
                    format!("unknown function '{full}' or unimported namespace '{namespace}'"),
                ))
            }
            _ => {
                let full = path.join(".");
                if let Some(index) = self.linker.get(&full) {
                    return Ok(CallTarget::Import(*index));
                }
                if abi::resolve_linker(&full).is_some() {
                    let index = self.add_linker(builder, &full)?;
                    return Ok(CallTarget::Import(index));
                }
                Err(Error::new(span, format!("unknown function '{full}'")))
            }
        }
    }

    #[allow(dead_code)]
    fn resolve_interface_call(
        &mut self,
        builder: &mut ModuleBuilder,
        sdk: &Sdk,
        types: &TypeTable,
        module: &str,
        method: &str,
        span: Span,
    ) -> Result<usize, Error> {
        let interface = sdk
            .interface(module)
            .ok_or_else(|| Error::new(span, format!("unknown SDK module '{module}'")))?;
        let function = interface.functions.get(method).ok_or_else(|| {
            Error::new(
                span,
                format!(
                    "module '{module}' has no function '{method}'; run `juno sdk` to list the API"
                ),
            )
        })?;
        let (params, ret, permission) = resolve_sdk_function(interface, function, types, span)?;
        let entry = ResolvedImport {
            interface: interface.interface.clone(),
            method: function.name.clone(),
            params,
            ret,
            permission,
        };
        self.add(builder, entry)
    }

    #[allow(dead_code)]
    fn add_linker(&mut self, builder: &mut ModuleBuilder, path: &str) -> Result<usize, Error> {
        let symbol = abi::resolve_linker(path)
            .ok_or_else(|| Error::plain(format!("the Aster target does not provide '{path}'")))?;
        let entry = ResolvedImport {
            interface: symbol.interface.to_string(),
            method: symbol.method.to_string(),
            params: vec![Ty::Any; symbol.params],
            ret: host_result_ty(symbol.result),
            permission: symbol.permission,
        };
        let index = self.add(builder, entry)?;
        self.linker.insert(path.to_string(), index);
        Ok(index)
    }

    fn entry(&self, index: usize) -> &ResolvedImport {
        &self.entries[index]
    }
}

fn resolve_sdk_function(
    interface: &Interface,
    function: &SdkFunction,
    types: &TypeTable,
    span: Span,
) -> Result<(Vec<Ty>, Ty, Option<&'static str>), Error> {
    let spec = abi::resolve(&interface.interface, &function.name).ok_or_else(|| {
        Error::new(
            span,
            format!(
                "SDK entry {}.{} is not backed by the Aster VM; refusing to expose an unenforced capability",
                interface.interface, function.name
            ),
        )
    })?;
    if spec.params != function.params.len() {
        return Err(Error::new(
            span,
            format!(
                "SDK signature for {}.{} has {} parameters but the VM expects {}",
                interface.interface,
                function.name,
                function.params.len(),
                spec.params
            ),
        ));
    }
    let params = function
        .params
        .iter()
        .map(|ty| types.resolve(ty))
        .collect::<Result<Vec<_>, _>>()?;
    let ret = types.resolve(&function.ret)?;
    let expected = host_result_ty(spec.result);
    if spec.result != HostResult::AnyRef && ret != expected {
        return Err(Error::new(
            span,
            format!(
                "SDK return type for {}.{} is {}, but the VM returns {}",
                interface.interface,
                function.name,
                ret.name(),
                expected.name()
            ),
        ));
    }
    Ok((params, ret, spec.permission))
}

fn host_result_ty(result: HostResult) -> Ty {
    match result {
        HostResult::Unit => Ty::Unit,
        HostResult::I32 => Ty::Int,
        HostResult::I64 => Ty::Long,
        HostResult::Bool => Ty::Bool,
        HostResult::String => Ty::String,
        HostResult::AnyRef => Ty::Any,
    }
}

fn callee_path(expression: &Expr) -> Option<Vec<String>> {
    match expression {
        Expr::Var(name, _) => Some(vec![name.clone()]),
        Expr::Member { object, name, .. } | Expr::OptionalMember { object, name, .. } => {
            let mut path = callee_path(object)?;
            path.push(name.clone());
            Some(path)
        }
        _ => None,
    }
}

fn avm_type(ty: &Ty) -> Type {
    match ty {
        Ty::Int => Type::I32,
        Ty::Long => Type::I64,
        Ty::Float => Type::F64,
        Ty::Bool => Type::Bool,
        Ty::String => Type::String,
        Ty::Unit => Type::Unit,
        Ty::Undefined => Type::Unit,
        Ty::StringLiteral(_) | Ty::Template(_) => Type::String,
        Ty::Null
        | Ty::Any
        | Ty::Named(_)
        | Ty::Class(_)
        | Ty::Enum(_)
        | Ty::Generic(_)
        | Ty::KeyOf(_) => Type::AnyRef,
        Ty::Applied { .. }
        | Ty::Object(_)
        | Ty::Array(_)
        | Ty::Tuple(_)
        | Ty::Intersection(_)
        | Ty::Union(_)
        | Ty::Function { .. }
        | Ty::Conditional { .. }
        | Ty::Mapped { .. } => Type::AnyRef,
    }
}

fn avm_types(values: &[Ty]) -> Vec<Type> {
    values.iter().map(avm_type).collect()
}

fn avm_result(ty: &Ty) -> Option<Type> {
    if ty.is_unit() {
        None
    } else {
        Some(avm_type(ty))
    }
}

#[derive(Default)]
struct DataPool {
    bytes: Vec<u8>,
    interned: BTreeMap<String, (u32, u32)>,
}

impl DataPool {
    fn intern(&mut self, text: &str) -> (u32, u32) {
        if let Some(existing) = self.interned.get(text) {
            return *existing;
        }
        let offset = self.bytes.len() as u32;
        self.bytes.extend_from_slice(text.as_bytes());
        let value = (offset, text.len() as u32);
        self.interned.insert(text.to_string(), value);
        value
    }

    fn finish(self) -> Vec<u8> {
        self.bytes
    }
}

// ---- function compiler --------------------------------------------------

#[derive(Clone, Debug)]
struct Var {
    reg: u8,
    ty: Ty,
    mutable: bool,
    boxed: bool,
}

enum PreparedTarget {
    Var(Var),
    Member {
        object: u8,
        index: u16,
        ty: Ty,
    },
    Array {
        object: u8,
        index: u8,
        ty: Ty,
    },
    Map {
        object: u8,
        key: u8,
        ty: Ty,
    },
    ClassIndex {
        object: u8,
        index: u8,
        ty: Ty,
        getter: Option<MethodInfo>,
        setter: Option<MethodInfo>,
    },
}

impl PreparedTarget {
    fn ty(&self) -> &Ty {
        match self {
            Self::Var(var) => &var.ty,
            Self::Member { ty, .. }
            | Self::Array { ty, .. }
            | Self::Map { ty, .. }
            | Self::ClassIndex { ty, .. } => ty,
        }
    }
}

struct FnCompiler<'a> {
    asm: Assembler,
    ctx: &'a mut ModuleContext,
    sdk: &'a Sdk,
    types: &'a TypeTable,
    scopes: Vec<BTreeMap<String, Var>>,
    next_local: u8,
    temps: u8,
    next_label: u32,
    breaks: Vec<String>,
    continues: Vec<String>,
    labels: Vec<(String, String, Option<String>)>,
    pending_label: Option<String>,
    finally_blocks: Vec<Block>,
    with_stack: Vec<(String, Ty)>,
    ret: Ty,
    boxed: BTreeSet<String>,
    env: BTreeMap<String, Ty>,
    arg_offset: u8,
    is_async: bool,
    allow_readonly: bool,
}

impl<'a> FnCompiler<'a> {
    #[allow(clippy::too_many_arguments)]
    fn new(
        ctx: &'a mut ModuleContext,
        sdk: &'a Sdk,
        types: &'a TypeTable,
        ret: Ty,
        boxed: BTreeSet<String>,
        env: BTreeMap<String, Ty>,
        arg_offset: u8,
        is_async: bool,
    ) -> Self {
        Self {
            asm: Assembler::new(),
            ctx,
            sdk,
            types,
            scopes: Vec::new(),
            next_local: LOCAL_BASE,
            temps: 0,
            next_label: 0,
            breaks: Vec::new(),
            continues: Vec::new(),
            labels: Vec::new(),
            pending_label: None,
            finally_blocks: Vec::new(),
            with_stack: Vec::new(),
            ret,
            boxed,
            env,
            arg_offset,
            is_async,
            allow_readonly: false,
        }
    }

    fn resolve(&self, ty: &Ty) -> Result<Ty, Error> {
        self.types.resolve_with(ty, &self.env)
    }

    fn compile_block(&mut self, block: &Block) -> Result<(), Error> {
        self.scopes.push(BTreeMap::new());
        let mark = self.next_local;
        for statement in &block.statements {
            self.compile_statement(statement)?;
        }
        self.scopes.pop();
        self.next_local = mark;
        Ok(())
    }

    fn compile_statement(&mut self, statement: &Stmt) -> Result<(), Error> {
        let mark = self.temps;
        let result = self.compile_statement_inner(statement);
        self.temps = mark;
        result
    }

    fn compile_statement_inner(&mut self, statement: &Stmt) -> Result<(), Error> {
        match statement {
            Stmt::Let {
                pattern,
                mutable,
                ty,
                value,
                span,
            } => {
                let (reg, actual) = self.expression(value)?;
                let target_ty = if let Some(declared) = ty {
                    let declared = self.resolve(declared)?;
                    self.check_assign(&actual, &declared, *span, "variable initializer")?;
                    declared
                } else {
                    actual.clone()
                };
                let reg = self.coerce(reg, &actual, &target_ty)?;
                self.bind_pattern(pattern, &target_ty, reg, *mutable)?;
                Ok(())
            }
            Stmt::Assign {
                target,
                value,
                span,
            } => {
                let mut prepared = self.prepare_target(target)?;
                let (reg, actual) = self.expression(value)?;
                let expected = prepared.ty().clone();
                self.check_assign(&actual, &expected, *span, "assignment")?;
                let reg = self.coerce(reg, &actual, &expected)?;
                self.write_prepared(&mut prepared, reg)?;
                Ok(())
            }
            Stmt::CompoundAssign {
                target,
                op,
                value,
                span,
            } => {
                if matches!(op, BinaryOp::And | BinaryOp::Or | BinaryOp::Nullish) {
                    return self.compile_logical_assign(target, *op, value, *span);
                }
                let mut prepared = self.prepare_target(target)?;
                let (current, current_ty) = self.read_prepared(&prepared)?;
                let (right, right_ty) = self.expression(value)?;
                let mark = self.temps;
                let dest = self.alloc_temp()?;
                let result_ty =
                    self.binary(*op, &current_ty, &right_ty, dest, current, right, *span)?;
                let result = self.coerce(dest, &result_ty, prepared.ty())?;
                self.write_prepared(&mut prepared, result)?;
                self.temps = mark;
                Ok(())
            }
            Stmt::Expr(expression) => {
                self.expression(expression)?;
                Ok(())
            }
            Stmt::If {
                condition,
                then_block,
                else_block,
                ..
            } => {
                let (condition_reg, condition_ty) = self.expression(condition)?;
                self.expect_type(&condition_ty, &Ty::Bool, condition.span(), "if condition")?;
                let else_label = self.fresh_label("if_else");
                let end_label = self.fresh_label("if_end");
                self.asm.br_if_not(condition_reg, &else_label);
                self.compile_block(then_block)?;
                if else_block.is_some() {
                    self.asm.jump(&end_label);
                }
                self.asm.label(&else_label);
                if let Some(else_block) = else_block {
                    self.compile_block(else_block)?;
                    self.asm.label(&end_label);
                }
                Ok(())
            }
            Stmt::While {
                condition, body, ..
            } => {
                let start = self.fresh_label("while_start");
                let end = self.fresh_label("while_end");
                self.asm.label(&start);
                let (condition_reg, condition_ty) = self.expression(condition)?;
                self.expect_type(
                    &condition_ty,
                    &Ty::Bool,
                    condition.span(),
                    "while condition",
                )?;
                self.asm.br_if_not(condition_reg, &end);
                let label_mark = self.register_label(end.clone(), Some(start.clone()));
                self.breaks.push(end.clone());
                self.continues.push(start.clone());
                let result = self.compile_block(body);
                self.breaks.pop();
                self.continues.pop();
                self.labels.truncate(label_mark);
                result?;
                self.asm.jump(&start);
                self.asm.label(&end);
                Ok(())
            }
            Stmt::DoWhile {
                body, condition, ..
            } => {
                let start = self.fresh_label("do_start");
                let check = self.fresh_label("do_check");
                let end = self.fresh_label("do_end");
                self.asm.label(&start);
                let label_mark = self.register_label(end.clone(), Some(check.clone()));
                self.breaks.push(end.clone());
                self.continues.push(check.clone());
                let result = self.compile_block(body);
                self.breaks.pop();
                self.continues.pop();
                self.labels.truncate(label_mark);
                result?;
                self.asm.label(&check);
                let (condition_reg, condition_ty) = self.expression(condition)?;
                self.expect_type(
                    &condition_ty,
                    &Ty::Bool,
                    condition.span(),
                    "do...while condition",
                )?;
                self.asm.br_if(condition_reg, &start);
                self.asm.label(&end);
                Ok(())
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
                ..
            } => {
                self.scopes.push(BTreeMap::new());
                let local_mark = self.next_local;
                if let Some(init) = init {
                    self.compile_statement(init)?;
                }
                let start = self.fresh_label("for_start");
                let update_label = self.fresh_label("for_update");
                let end = self.fresh_label("for_end");
                self.asm.label(&start);
                if let Some(condition) = condition {
                    let (condition_reg, condition_ty) = self.expression(condition)?;
                    self.expect_type(&condition_ty, &Ty::Bool, condition.span(), "for condition")?;
                    self.asm.br_if_not(condition_reg, &end);
                }
                let label_mark = self.register_label(end.clone(), Some(update_label.clone()));
                self.breaks.push(end.clone());
                self.continues.push(update_label.clone());
                let result = self.compile_block(body);
                self.breaks.pop();
                self.continues.pop();
                self.labels.truncate(label_mark);
                result?;
                self.asm.label(&update_label);
                if let Some(update) = update {
                    self.compile_statement(update)?;
                }
                self.asm.jump(&start);
                self.asm.label(&end);
                self.scopes.pop();
                self.next_local = local_mark;
                Ok(())
            }
            Stmt::ForOf {
                pattern,
                iterable,
                body,
                mutable,
                ..
            } => self.compile_for_of(pattern, iterable, body, *mutable),
            Stmt::ForIn {
                pattern,
                object,
                body,
                mutable,
                ..
            } => self.compile_for_in(pattern, object, body, *mutable),
            Stmt::Labeled {
                label, statement, ..
            } => {
                let previous = self.pending_label.take();
                self.pending_label = Some(label.clone());
                let result = self.compile_statement(statement);
                self.pending_label = previous;
                result
            }
            Stmt::Switch {
                value,
                cases,
                default,
                fallthrough,
                ..
            } => self.compile_switch(value, cases, default.as_ref(), *fallthrough),
            Stmt::Return { value, span } => {
                let ret = self.ret.clone();
                match (value, &ret) {
                    (None, Ty::Unit) => {}
                    (None, expected) => {
                        return Err(Error::new(
                            *span,
                            format!("missing return value; function returns {}", expected.name()),
                        ));
                    }
                    (Some(value), expected) => {
                        let (reg, actual) = self.expression(value)?;
                        self.check_assign(&actual, expected, *span, "return value")?;
                        let reg = self.coerce(reg, &actual, expected)?;
                        self.asm.reg(Op::Mov, 0, reg);
                    }
                }
                self.run_finally_blocks()?;
                self.asm.ret();
                Ok(())
            }
            Stmt::Break { label, span } => {
                let target = if let Some(label) = label {
                    self.labels
                        .iter()
                        .rev()
                        .find(|(name, _, _)| name == label)
                        .map(|(_, target, _)| target.clone())
                        .ok_or_else(|| {
                            Error::new(*span, format!("unknown break label '{label}'"))
                        })?
                } else {
                    self.breaks
                        .last()
                        .cloned()
                        .ok_or_else(|| Error::new(*span, "`break` outside a loop or switch"))?
                };
                self.run_finally_blocks()?;
                self.asm.jump(&target);
                Ok(())
            }
            Stmt::Continue { label, span } => {
                let target = if let Some(label) = label {
                    self.labels
                        .iter()
                        .rev()
                        .find(|(name, _, _)| name == label)
                        .and_then(|(_, _, target)| target.clone())
                        .ok_or_else(|| {
                            Error::new(*span, format!("unknown continue label '{label}'"))
                        })?
                } else {
                    self.continues
                        .last()
                        .cloned()
                        .ok_or_else(|| Error::new(*span, "`continue` outside a loop"))?
                };
                self.run_finally_blocks()?;
                self.asm.jump(&target);
                Ok(())
            }
            Stmt::Throw { value, .. } => {
                let (reg, _ty) = self.expression(value)?;
                self.asm.throw(reg);
                self.asm.trap(0);
                Ok(())
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => self.compile_try(body, catch.as_ref(), finally.as_ref()),
            Stmt::With { object, body, .. } => self.compile_with(object, body),
        }
    }

    fn compile_for_of(
        &mut self,
        pattern: &Pattern,
        iterable: &Expr,
        body: &Block,
        mutable: bool,
    ) -> Result<(), Error> {
        let (iterable_reg, iterable_ty) = self.expression(iterable)?;
        let iterable_ty = self.resolve(&iterable_ty)?;
        self.scopes.push(BTreeMap::new());
        let local_mark = self.next_local;
        let iterable_local = self.alloc_local()?;
        self.asm.reg(Op::Mov, iterable_local, iterable_reg);
        let index_local = self.alloc_local()?;
        self.asm.const_i32(index_local, 0);
        let length_local = self.alloc_local()?;

        let element_ty = match &iterable_ty {
            Ty::Array(element) => {
                self.asm.array_len(length_local, iterable_local);
                (**element).clone()
            }
            Ty::Applied { name, args } if name == "Map" => {
                self.asm.map_len(length_local, iterable_local);
                let key = args.first().cloned().unwrap_or(Ty::Any);
                let value = args.get(1).cloned().unwrap_or(Ty::Any);
                Ty::Array(Box::new(Ty::Union(vec![key, value])))
            }
            Ty::String => {
                self.asm.string_len(length_local, iterable_local);
                Ty::Int
            }
            other => {
                return Err(Error::plain(format!(
                    "`for...of` cannot iterate {}",
                    other.name()
                )));
            }
        };
        let start = self.fresh_label("forof_start");
        let update = self.fresh_label("forof_update");
        let end = self.fresh_label("forof_end");
        self.asm.label(&start);
        let condition = self.alloc_temp()?;
        self.asm
            .reg3(Op::I32LtS, condition, index_local, length_local);
        self.asm.br_if_not(condition, &end);
        let element = self.alloc_temp()?;
        match &iterable_ty {
            Ty::Array(_) => self.asm.array_get(element, iterable_local, index_local),
            Ty::Applied { name, .. } if name == "Map" => {
                let key = self.alloc_temp()?;
                let value = self.alloc_temp()?;
                self.asm.map_key_at(key, iterable_local, index_local);
                self.asm.map_value_at(value, iterable_local, index_local);
                let array_type = self.ctx.struct_type(2)?;
                let _ = array_type;
                let length = self.alloc_temp()?;
                self.asm.const_i32(length, 2);
                self.asm.array_new(element, length, 0);
                let zero = self.alloc_temp()?;
                self.asm.const_i32(zero, 0);
                self.asm.array_set(element, zero, key);
                let one = self.alloc_temp()?;
                self.asm.const_i32(one, 1);
                self.asm.array_set(element, one, value);
            }
            Ty::String => self
                .asm
                .reg3(Op::StringByteAt, element, iterable_local, index_local),
            _ => unreachable!(),
        }
        self.scopes.push(BTreeMap::new());
        self.bind_pattern(pattern, &element_ty, element, mutable)?;
        let label_mark = self.register_label(end.clone(), Some(update.clone()));
        self.breaks.push(end.clone());
        self.continues.push(update.clone());
        let result = self.compile_block(body);
        self.breaks.pop();
        self.continues.pop();
        self.labels.truncate(label_mark);
        result?;
        self.scopes.pop();
        self.asm.label(&update);
        let one = self.alloc_temp()?;
        self.asm.const_i32(one, 1);
        self.asm.reg3(Op::I32Add, index_local, index_local, one);
        self.asm.jump(&start);
        self.asm.label(&end);
        self.scopes.pop();
        self.next_local = local_mark;
        Ok(())
    }

    fn compile_for_in(
        &mut self,
        pattern: &Pattern,
        object: &Expr,
        body: &Block,
        mutable: bool,
    ) -> Result<(), Error> {
        let (object_reg, object_ty) = self.expression(object)?;
        let object_ty = self.resolve(&object_ty)?;
        if let Ty::Applied { name, args } = &object_ty
            && name == "Map"
        {
            let key_ty = args.first().cloned().unwrap_or(Ty::Any);
            self.scopes.push(BTreeMap::new());
            let local_mark = self.next_local;
            let map_local = self.alloc_local()?;
            self.asm.reg(Op::Mov, map_local, object_reg);
            let index_local = self.alloc_local()?;
            self.asm.const_i32(index_local, 0);
            let length_local = self.alloc_local()?;
            self.asm.map_len(length_local, map_local);
            let start = self.fresh_label("forin_start");
            let update = self.fresh_label("forin_update");
            let end = self.fresh_label("forin_end");
            self.asm.label(&start);
            let condition = self.alloc_temp()?;
            self.asm
                .reg3(Op::I32LtS, condition, index_local, length_local);
            self.asm.br_if_not(condition, &end);
            let key = self.alloc_temp()?;
            self.asm.map_key_at(key, map_local, index_local);
            self.scopes.push(BTreeMap::new());
            self.bind_pattern(pattern, &key_ty, key, mutable)?;
            let label_mark = self.register_label(end.clone(), Some(update.clone()));
            self.breaks.push(end.clone());
            self.continues.push(update.clone());
            let result = self.compile_block(body);
            self.breaks.pop();
            self.continues.pop();
            self.labels.truncate(label_mark);
            result?;
            self.scopes.pop();
            self.asm.label(&update);
            let one = self.alloc_temp()?;
            self.asm.const_i32(one, 1);
            self.asm.reg3(Op::I32Add, index_local, index_local, one);
            self.asm.jump(&start);
            self.asm.label(&end);
            self.scopes.pop();
            self.next_local = local_mark;
            return Ok(());
        }

        let keys = self.types.keys_of(&object_ty);
        if keys.is_empty()
            && !matches!(
                object_ty,
                Ty::Object(_) | Ty::Class(_) | Ty::Union(_) | Ty::Any
            )
        {
            return Err(Error::plain(format!(
                "`for...in` cannot enumerate {}",
                object_ty.name()
            )));
        }
        let span = object.span();
        let array = Expr::Array(
            keys.into_iter()
                .map(|key| ArrayEntry::Value(Expr::Str(key, span)))
                .collect(),
            span,
        );
        self.compile_for_of(pattern, &array, body, mutable)
    }

    fn compile_switch(
        &mut self,
        value: &Expr,
        cases: &[SwitchCase],
        default: Option<&Block>,
        fallthrough: bool,
    ) -> Result<(), Error> {
        let (value_reg, value_ty) = self.expression(value)?;
        let value_local = self.alloc_local()?;
        self.asm.reg(Op::Mov, value_local, value_reg);
        let end = self.fresh_label("switch_end");
        let labels: Vec<String> = cases
            .iter()
            .map(|_| self.fresh_label("switch_case"))
            .collect();
        let default_label = self.fresh_label("switch_default");
        let enum_patterns: Vec<Option<EnumPattern>> = if fallthrough {
            cases.iter().map(|_| None).collect()
        } else {
            cases
                .iter()
                .map(|case| self.enum_pattern(&case.value))
                .collect()
        };

        for (index, (case, label)) in cases.iter().zip(&labels).enumerate() {
            if let Some(pattern) = &enum_patterns[index] {
                let info = self
                    .ctx
                    .enums
                    .get(&pattern.enum_name)
                    .cloned()
                    .ok_or_else(|| {
                        Error::new(case.span, format!("unknown enum '{}'", pattern.enum_name))
                    })?;
                let variant = info.variants.get(&pattern.variant).ok_or_else(|| {
                    Error::new(
                        case.span,
                        format!(
                            "enum '{}' has no variant '{}'",
                            pattern.enum_name, pattern.variant
                        ),
                    )
                })?;
                let mark = self.temps;
                let tag = if info.all_simple {
                    value_local
                } else {
                    let tag = self.alloc_temp()?;
                    self.asm.struct_get(tag, value_local, 0);
                    tag
                };
                let ordinal = self.alloc_temp()?;
                self.asm.const_i32(ordinal, variant.ordinal);
                let equal = self.alloc_temp()?;
                self.asm.reg3(Op::I32Eq, equal, tag, ordinal);
                self.asm.br_if(equal, label);
                self.temps = mark;
                continue;
            }
            let (case_reg, case_ty) = self.expression(&case.value)?;
            let mark = self.temps;
            let equal = self.alloc_temp()?;
            self.binary(
                BinaryOp::Eq,
                &value_ty,
                &case_ty,
                equal,
                value_local,
                case_reg,
                case.span,
            )?;
            self.asm.br_if(equal, label);
            self.temps = mark;
        }
        if default.is_some() {
            self.asm.jump(&default_label);
        } else {
            self.asm.jump(&end);
        }
        let label_mark = self.register_label(end.clone(), None);
        self.breaks.push(end.clone());
        for (index, (case, label)) in cases.iter().zip(&labels).enumerate() {
            self.asm.label(label);
            self.scopes.push(BTreeMap::new());
            if let Some(pattern) = &enum_patterns[index] {
                let payload_types = {
                    let info = self.ctx.enums.get(&pattern.enum_name).expect("enum exists");
                    let variant = info.variants.get(&pattern.variant).expect("variant exists");
                    variant.payload.clone()
                };
                for (bind_index, binding) in pattern.bindings.iter().enumerate() {
                    let Expr::Var(name, span) = binding else {
                        return Err(Error::new(
                            binding.span(),
                            "enum pattern bindings must be simple names",
                        ));
                    };
                    if name == "_" {
                        continue;
                    }
                    let payload_ty = payload_types.get(bind_index).cloned().unwrap_or(Ty::Any);
                    let payload = self.alloc_temp()?;
                    self.asm
                        .struct_get(payload, value_local, (bind_index + 1) as u16);
                    self.bind_pattern(
                        &Pattern::Name(name.clone(), *span),
                        &payload_ty,
                        payload,
                        false,
                    )?;
                }
            }
            self.compile_block(&case.body)?;
            self.scopes.pop();
            if !fallthrough {
                self.asm.jump(&end);
            }
        }
        if let Some(default) = default {
            self.asm.label(&default_label);
            self.compile_block(default)?;
        }
        self.breaks.pop();
        self.labels.truncate(label_mark);
        self.asm.label(&end);
        Ok(())
    }

    fn enum_pattern(&self, case: &Expr) -> Option<EnumPattern> {
        let (enum_name, variant, bindings) = match case {
            Expr::Member { object, name, .. } => {
                let Expr::Var(enum_name, _) = object.as_ref() else {
                    return None;
                };
                (enum_name.clone(), name.clone(), Vec::new())
            }
            Expr::Call { callee, args, .. } => {
                let Expr::Member { object, name, .. } = callee.as_ref() else {
                    return None;
                };
                let Expr::Var(enum_name, _) = object.as_ref() else {
                    return None;
                };
                let bindings = args
                    .iter()
                    .filter_map(|arg| match arg {
                        CallArg::Value(value) => Some(value.clone()),
                        CallArg::Spread(..) => None,
                    })
                    .collect();
                (enum_name.clone(), name.clone(), bindings)
            }
            _ => return None,
        };
        if !self.ctx.enums.contains_key(&enum_name) {
            return None;
        }
        Some(EnumPattern {
            enum_name,
            variant,
            bindings,
        })
    }

    fn compile_try(
        &mut self,
        body: &Block,
        catch: Option<&CatchClause>,
        finally: Option<&Block>,
    ) -> Result<(), Error> {
        let handler = self.fresh_label("catch");
        let after = self.fresh_label("after_try");
        if let Some(finally) = finally {
            self.finally_blocks.push(finally.clone());
        }
        self.asm.push_handler(&handler);
        let body_result = self.compile_block(body);
        self.asm.pop_handler();
        if let Err(error) = body_result {
            if finally.is_some() {
                self.finally_blocks.pop();
            }
            return Err(error);
        }
        self.asm.jump(&after);
        self.asm.label(&handler);
        if let Some(catch) = catch {
            let value = self.alloc_temp()?;
            self.asm.catch_value(value);
            self.scopes.push(BTreeMap::new());
            self.bind_pattern(&catch.pattern, &Ty::Any, value, false)?;
            let result = self.compile_block(&catch.body);
            self.scopes.pop();
            result?;
        } else {
            if finally.is_some() {
                self.finally_blocks.pop();
            }
            if let Some(finally) = finally {
                self.compile_block(finally)?;
            }
            let value = self.alloc_temp()?;
            self.asm.catch_value(value);
            self.asm.throw(value);
            self.asm.trap(0);
            self.asm.label(&after);
            if let Some(finally) = finally {
                self.compile_block(finally)?;
            }
            return Ok(());
        }
        self.asm.label(&after);
        if finally.is_some() {
            self.finally_blocks.pop();
        }
        if let Some(finally) = finally {
            self.compile_block(finally)?;
        }
        Ok(())
    }

    fn run_finally_blocks(&mut self) -> Result<(), Error> {
        if self.finally_blocks.is_empty() {
            return Ok(());
        }
        let blocks = std::mem::take(&mut self.finally_blocks);
        for block in blocks.iter().rev() {
            self.compile_block(block)?;
        }
        self.finally_blocks = blocks;
        Ok(())
    }

    // ---- expressions -----------------------------------------------------

    fn expression(&mut self, expression: &Expr) -> Result<(u8, Ty), Error> {
        let mark = self.temps;
        let result = self.expression_inner(expression)?;
        debug_assert_eq!(self.temps, mark + 1, "expression must leave one temp");
        Ok(result)
    }

    fn expression_inner(&mut self, expression: &Expr) -> Result<(u8, Ty), Error> {
        match expression {
            Expr::Int(value, span) => {
                let reg = self.alloc_temp()?;
                if *value < i32::MIN as i64 || *value > u32::MAX as i64 {
                    return Err(Error::new(
                        *span,
                        "integer literal does not fit a 32-bit number; add `L` for long",
                    ));
                }
                let value = if *value < 0 {
                    *value as i32
                } else {
                    (*value as u32) as i32
                };
                self.asm.const_i32(reg, value);
                Ok((reg, Ty::Int))
            }
            Expr::Long(value, _) => {
                let reg = self.alloc_temp()?;
                self.asm.const_i64(reg, *value);
                Ok((reg, Ty::Long))
            }
            Expr::Float(value, _) => {
                let reg = self.alloc_temp()?;
                self.asm.const_f64(reg, *value);
                Ok((reg, Ty::Float))
            }
            Expr::Bool(value, _) => {
                let reg = self.alloc_temp()?;
                self.const_bool(reg, *value)?;
                Ok((reg, Ty::Bool))
            }
            Expr::Str(value, _) => {
                let reg = self.string_literal(value)?;
                Ok((reg, Ty::StringLiteral(value.clone())))
            }
            Expr::Null(_) => {
                let reg = self.alloc_temp()?;
                self.asm.const_null(reg);
                Ok((reg, Ty::Null))
            }
            Expr::Undefined(_) => {
                let reg = self.alloc_temp()?;
                self.asm.const_unit(reg);
                Ok((reg, Ty::Undefined))
            }
            Expr::Var(name, span) => self.variable_value(name, *span),
            Expr::Template(parts, _) => self.template(parts),
            Expr::Array(entries, _) => self.array_literal(entries),
            Expr::Object(entries, span) => self.object_literal(entries, *span),
            Expr::Member { object, name, span } => self.member(object, name, *span, false),
            Expr::OptionalMember { object, name, span } => self.member(object, name, *span, true),
            Expr::Index {
                object,
                index,
                span,
            } => self.index(object, index, *span, false),
            Expr::OptionalIndex {
                object,
                index,
                span,
            } => self.index(object, index, *span, true),
            Expr::Call {
                callee,
                args,
                type_args,
                optional,
                span,
            } => self.call(callee, args, type_args, *optional, *span),
            Expr::New {
                callee,
                args,
                type_args,
                span,
            } => self.new_expression(callee, args, type_args, *span),
            Expr::JsxTag { name, span } => self.jsx_tag(name, *span),
            Expr::Ternary {
                condition,
                then_value,
                else_value,
                ..
            } => self.ternary(condition, then_value, else_value),
            Expr::Closure { id, .. } => self.closure(*id),
            Expr::NonNull { value, .. } => {
                let (reg, ty) = self.expression(value)?;
                Ok((reg, non_nullish(&ty).unwrap_or(Ty::Any)))
            }
            Expr::Delete { target, .. } => self.delete(target),
            Expr::Await { value, span } => {
                if !self.is_async {
                    return Err(Error::new(
                        *span,
                        "`await` is only allowed inside an async function",
                    ));
                }
                let mark = self.temps;
                let dest = self.alloc_temp()?;
                let (reg, ty) = self.expression(value)?;
                self.asm.await_value(dest, reg);
                let resolved = match ty {
                    Ty::Applied { name, args } if name == "Task" || name == "Promise" => {
                        args.first().cloned().unwrap_or(Ty::Any)
                    }
                    other => other,
                };
                let _ = span;
                self.temps = mark + 1;
                Ok((dest, resolved))
            }
            Expr::Unary { op, value, span } => self.unary(*op, value, *span),
            Expr::Update {
                target,
                op,
                prefix,
                span,
            } => self.update(target, *op, *prefix, *span),
            Expr::Binary {
                op,
                left,
                right,
                span,
            } => {
                if *op == BinaryOp::Nullish {
                    return self.nullish(left, right);
                }
                if matches!(op, BinaryOp::And | BinaryOp::Or) {
                    return self.logical(*op, left, right, *span);
                }
                let mark = self.temps;
                let dest = self.alloc_temp()?;
                let (left_reg, left_ty) = self.expression(left)?;
                let (right_reg, right_ty) = self.expression(right)?;
                let ty = self.binary(*op, &left_ty, &right_ty, dest, left_reg, right_reg, *span)?;
                self.temps = mark + 1;
                Ok((dest, ty))
            }
        }
    }

    fn variable_value(&mut self, name: &str, span: Span) -> Result<(u8, Ty), Error> {
        if let Some(var) = self.lookup_optional(name) {
            return self.read_var(&var);
        }
        if name == "this" {
            return Err(Error::new(span, "`this` is not available here"));
        }
        if self.ctx.generic_functions.contains_key(name) && !self.ctx.functions.contains_key(name) {
            return Err(Error::new(
                span,
                format!("generic function '{name}' needs type arguments at a call site"),
            ));
        }
        if let Some(function) = self.ctx.functions.get(name).cloned() {
            let reg = self.alloc_temp()?;
            self.asm.ref_func(reg, function.index);
            return Ok((
                reg,
                Ty::Function {
                    params: function.params.clone(),
                    ret: Box::new(function.ret.clone()),
                    dynamic_this: false,
                },
            ));
        }
        if let Some(index) = self.ctx.imports.named.get(name).copied() {
            let reg = self.alloc_temp()?;
            let thunk = self.ctx.import_thunk(self.types, index);
            self.asm.ref_func(reg, thunk);
            let entry = self.ctx.imports.entry(index);
            return Ok((
                reg,
                Ty::Function {
                    params: entry.params.clone(),
                    ret: Box::new(entry.ret.clone()),
                    dynamic_this: false,
                },
            ));
        }
        if self.ctx.classes.contains_key(name) {
            let info = self.ctx.classes[name].clone();
            let reg = self.alloc_temp()?;
            self.asm.ref_func(reg, info.new_function);
            return Ok((
                reg,
                Ty::Function {
                    params: info.new_params.clone(),
                    ret: Box::new(Ty::Class(name.to_string())),
                    dynamic_this: false,
                },
            ));
        }
        let with_field = self.with_stack.iter().rev().find_map(|(with_name, ty)| {
            self.types
                .field(ty, name)
                .map(|(index, field_ty)| (with_name.clone(), index, field_ty))
        });
        if let Some((with_name, index, field_ty)) = with_field {
            let mark = self.temps;
            let var = self
                .lookup_optional(&with_name)
                .ok_or_else(|| Error::new(span, format!("unknown variable '{with_name}'")))?;
            let (object_reg, _) = self.read_var(&var)?;
            let dest = self.alloc_temp()?;
            self.asm.struct_get(dest, object_reg, index as u16);
            self.temps = mark + 1;
            return Ok((dest, field_ty));
        }
        Err(Error::new(span, format!("unknown variable '{name}'")))
    }

    fn jsx_tag(&mut self, name: &str, _span: Span) -> Result<(u8, Ty), Error> {
        if let Some(function) = self.ctx.functions.get(name).cloned() {
            let reg = self.alloc_temp()?;
            self.asm.ref_func(reg, function.index);
            return Ok((
                reg,
                Ty::Function {
                    params: function.params.clone(),
                    ret: Box::new(function.ret.clone()),
                    dynamic_this: false,
                },
            ));
        }
        if let Some(index) = self.ctx.imports.named.get(name).copied() {
            let reg = self.alloc_temp()?;
            let thunk = self.ctx.import_thunk(self.types, index);
            self.asm.ref_func(reg, thunk);
            let entry = self.ctx.imports.entry(index);
            return Ok((
                reg,
                Ty::Function {
                    params: entry.params.clone(),
                    ret: Box::new(entry.ret.clone()),
                    dynamic_this: false,
                },
            ));
        }
        if let Some(info) = self.ctx.classes.get(name).cloned() {
            let reg = self.alloc_temp()?;
            self.asm.ref_func(reg, info.new_function);
            return Ok((
                reg,
                Ty::Function {
                    params: info.new_params.clone(),
                    ret: Box::new(Ty::Class(name.to_string())),
                    dynamic_this: false,
                },
            ));
        }
        let reg = self.string_literal(name)?;
        Ok((reg, Ty::String))
    }

    fn template(&mut self, parts: &[TemplatePart]) -> Result<(u8, Ty), Error> {
        let mark = self.temps;
        let dest = self.alloc_temp()?;
        let empty = self.string_literal("")?;
        self.asm.reg(Op::Mov, dest, empty);
        for part in parts {
            let (value, _ty) = match part {
                TemplatePart::Text(text) => {
                    let reg = self.string_literal(text)?;
                    (reg, Ty::String)
                }
                TemplatePart::Expr(expression) => {
                    let (reg, ty) = self.expression(expression)?;
                    if ty != Ty::String {
                        let string = self.alloc_temp()?;
                        self.asm.to_string(string, reg);
                        (string, Ty::String)
                    } else {
                        (reg, ty)
                    }
                }
            };
            let next = self.alloc_temp()?;
            self.asm.reg3(Op::StringConcat, next, dest, value);
            self.asm.reg(Op::Mov, dest, next);
            self.temps = mark + 1;
        }
        let _ = self.temps;
        Ok((dest, Ty::String))
    }

    fn array_literal(&mut self, entries: &[ArrayEntry]) -> Result<(u8, Ty), Error> {
        enum Prepared {
            Value(u8),
            Spread(u8),
        }

        let mark = self.temps;
        let dest = self.alloc_temp()?;
        let mut prepared = Vec::with_capacity(entries.len());
        let mut element_types = Vec::new();
        let mut has_spread = false;
        for entry in entries {
            match entry {
                ArrayEntry::Value(value) => {
                    let (reg, ty) = self.expression(value)?;
                    let ty = self.resolve(&ty)?;
                    element_types.push(ty);
                    prepared.push(Prepared::Value(reg));
                }
                ArrayEntry::Spread(value, _) => {
                    has_spread = true;
                    let (reg, ty) = self.expression(value)?;
                    let ty = self.resolve(&ty)?;
                    let Ty::Array(element) = ty else {
                        return Err(Error::plain("array spread needs an array value"));
                    };
                    element_types.push((*element).clone());
                    prepared.push(Prepared::Spread(reg));
                }
            }
        }
        let prepared_end = self.temps;
        let length = self.alloc_temp()?;
        let length_mark = self.temps;
        self.asm.const_i32(length, 0);
        for item in &prepared {
            match item {
                Prepared::Value(..) => {
                    let one = self.alloc_temp()?;
                    self.asm.const_i32(one, 1);
                    self.asm.reg3(Op::I32Add, length, length, one);
                }
                Prepared::Spread(reg) => {
                    let source_len = self.alloc_temp()?;
                    self.asm.array_len(source_len, *reg);
                    self.asm.reg3(Op::I32Add, length, length, source_len);
                }
            }
            self.temps = length_mark;
        }
        self.asm.array_new(dest, length, 0);
        self.temps = prepared_end;
        let write_index = self.alloc_temp()?;
        let write_mark = self.temps;
        self.asm.const_i32(write_index, 0);
        for item in &prepared {
            match item {
                Prepared::Value(reg) => {
                    self.asm.array_set(dest, write_index, *reg);
                    let one = self.alloc_temp()?;
                    self.asm.const_i32(one, 1);
                    self.asm.reg3(Op::I32Add, write_index, write_index, one);
                }
                Prepared::Spread(reg) => {
                    let source_len = self.alloc_temp()?;
                    self.asm.array_len(source_len, *reg);
                    let read_index = self.alloc_temp()?;
                    self.asm.const_i32(read_index, 0);
                    let loop_start = self.fresh_label("spread_start");
                    let loop_end = self.fresh_label("spread_end");
                    self.asm.label(&loop_start);
                    let condition = self.alloc_temp()?;
                    self.asm.reg3(Op::I32LtS, condition, read_index, source_len);
                    self.asm.br_if_not(condition, &loop_end);
                    let element = self.alloc_temp()?;
                    self.asm.array_get(element, *reg, read_index);
                    self.asm.array_set(dest, write_index, element);
                    let one = self.alloc_temp()?;
                    self.asm.const_i32(one, 1);
                    self.asm.reg3(Op::I32Add, read_index, read_index, one);
                    self.asm.reg3(Op::I32Add, write_index, write_index, one);
                    self.asm.jump(&loop_start);
                    self.asm.label(&loop_end);
                }
            }
            self.temps = write_mark;
        }
        let element = self.types.common_type(&element_types);
        let ty = if !has_spread
            && element_types.len() > 1
            && matches!(element, Ty::Any)
            && element_types
                .iter()
                .any(|candidate| candidate != &element_types[0])
        {
            Ty::Tuple(element_types.clone())
        } else {
            Ty::Array(Box::new(element))
        };
        self.temps = mark + 1;
        Ok((dest, ty))
    }

    fn object_literal(&mut self, entries: &[ObjectEntry], span: Span) -> Result<(u8, Ty), Error> {
        enum Prepared {
            Field {
                name: String,
                reg: u8,
                ty: Ty,
                span: Span,
            },
            Spread {
                reg: u8,
                fields: Vec<Field>,
            },
        }

        let mut parts: Vec<ObjectPart> = Vec::new();
        flatten_object_parts(entries, &mut parts)?;

        // Compile each value exactly once and keep its register while the shape
        // is assembled. Object literals are small; the temporary stack bound is
        // the only practical limit.
        let mark = self.temps;
        let dest = self.alloc_temp()?;
        let mut prepared = Vec::with_capacity(parts.len());
        for part in parts {
            match part {
                ObjectPart::Field(name, value, field_span) => {
                    let (reg, ty) = self.expression(&value)?;
                    let ty = self.resolve(&ty)?;
                    prepared.push(Prepared::Field {
                        name,
                        reg,
                        ty,
                        span: field_span,
                    });
                }
                ObjectPart::Spread(expression) => {
                    let (reg, ty) = self.expression(&expression)?;
                    let ty = self.resolve(&ty)?;
                    let Ty::Object(fields) = ty else {
                        return Err(Error::new(
                            expression.span(),
                            "object spread needs an object value",
                        ));
                    };
                    prepared.push(Prepared::Spread { reg, fields });
                }
            }
        }

        let prepared_end = self.temps;
        let mut names: BTreeMap<String, Field> = BTreeMap::new();
        for part in &prepared {
            match part {
                Prepared::Field { name, ty, span, .. } => {
                    names.insert(
                        name.clone(),
                        Field {
                            name: name.clone(),
                            ty: ty.clone(),
                            optional: false,
                            readonly: false,
                            span: *span,
                        },
                    );
                }
                Prepared::Spread { fields, .. } => {
                    for field in fields {
                        names.insert(field.name.clone(), field.clone());
                    }
                }
            }
        }
        let mut sorted: Vec<String> = names.keys().cloned().collect();
        sorted.sort();
        let type_index = self.ctx.struct_type(sorted.len())?;
        self.asm.struct_new(dest, type_index);

        for part in prepared {
            match part {
                Prepared::Field { name, reg, .. } => {
                    let index = sorted
                        .binary_search(&name)
                        .expect("field is in the sorted shape");
                    self.asm.struct_set(dest, reg, index as u16);
                }
                Prepared::Spread { reg, fields } => {
                    for (source_index, field) in fields.iter().enumerate() {
                        let target_index = sorted
                            .binary_search(&field.name)
                            .expect("spread field is in the shape");
                        let value = self.alloc_temp()?;
                        self.asm.struct_get(value, reg, source_index as u16);
                        self.asm.struct_set(dest, value, target_index as u16);
                        self.temps = prepared_end;
                    }
                }
            }
        }

        let ty = self
            .types
            .object(names.into_values().collect())
            .map_err(|error| Error::at(span.line, span.column, error.message))?;
        self.temps = mark + 1;
        Ok((dest, ty))
    }

    fn member(
        &mut self,
        object: &Expr,
        name: &str,
        span: Span,
        optional: bool,
    ) -> Result<(u8, Ty), Error> {
        // Enum variants: `Color.Red`.
        if let Expr::Var(enum_name, _) = object
            && let Some(info) = self.ctx.enums.get(enum_name).cloned()
            && let Some(variant) = info.variants.get(name)
        {
            if !variant.payload.is_empty() {
                return Err(Error::new(
                    span,
                    "payload enum variants must be called, not used as a value",
                ));
            }
            let reg = self.alloc_temp()?;
            self.asm.const_i32(reg, variant.ordinal);
            return Ok((reg, Ty::Enum(info.name.clone())));
        }

        let mark = self.temps;
        let dest = self.alloc_temp()?;
        let (object_reg, object_ty) = self.expression(object)?;
        let object_ty = self.resolve(&object_ty)?;
        let access_ty = non_nullish(&object_ty).ok_or_else(|| {
            Error::new(span, format!("cannot access `{name}` on a nullish value"))
        })?;

        if optional {
            let nullish = self.alloc_temp()?;
            self.asm.is_nullish(nullish, object_reg);
            let null_label = self.fresh_label("opt_null");
            let end_label = self.fresh_label("opt_end");
            self.asm.br_if(nullish, &null_label);
            let (value, ty) = self.member_from_reg(dest, object_reg, &access_ty, name, span)?;
            self.asm.reg(Op::Mov, dest, value);
            self.asm.jump(&end_label);
            self.asm.label(&null_label);
            self.asm.const_null(dest);
            self.asm.label(&end_label);
            self.temps = mark + 1;
            return Ok((dest, Ty::Union(vec![ty, Ty::Null])));
        }

        let (value, ty) = self.member_from_reg(dest, object_reg, &access_ty, name, span)?;
        self.asm.reg(Op::Mov, dest, value);
        self.temps = mark + 1;
        Ok((dest, ty))
    }

    fn member_from_reg(
        &mut self,
        dest: u8,
        object_reg: u8,
        object_ty: &Ty,
        name: &str,
        span: Span,
    ) -> Result<(u8, Ty), Error> {
        if name == "length" {
            match object_ty {
                Ty::Array(_) => {
                    self.asm.array_len(dest, object_reg);
                    return Ok((dest, Ty::Int));
                }
                Ty::String | Ty::StringLiteral(_) | Ty::Template(_) => {
                    self.asm.string_len(dest, object_reg);
                    return Ok((dest, Ty::Int));
                }
                _ => {}
            }
        }
        if name == "size"
            && let Ty::Applied { name, .. } = object_ty
            && name == "Map"
        {
            self.asm.map_len(dest, object_reg);
            return Ok((dest, Ty::Int));
        }
        if let Ty::Class(class_name) = object_ty
            && let Some(class) = self.ctx.classes.get(class_name)
            && let Some(method) = class.methods.get(name)
        {
            // Reading a method as a value is not supported without a bound
            // method object; report a useful error.
            let _ = method;
            return Err(Error::new(
                span,
                format!("class method '{name}' must be called, not read as a value"),
            ));
        }
        let (index, field_ty) = self.field(object_ty, name, span)?;
        self.asm.struct_get(dest, object_reg, index as u16);
        Ok((dest, field_ty))
    }

    fn index(
        &mut self,
        object: &Expr,
        index: &Expr,
        span: Span,
        optional: bool,
    ) -> Result<(u8, Ty), Error> {
        let mark = self.temps;
        let dest = self.alloc_temp()?;
        let (object_reg, object_ty) = self.expression(object)?;
        let object_ty = self.resolve(&object_ty)?;
        let access_ty = non_nullish(&object_ty)
            .ok_or_else(|| Error::new(span, "cannot index a nullish value"))?;
        if optional {
            let nullish = self.alloc_temp()?;
            self.asm.is_nullish(nullish, object_reg);
            let null_label = self.fresh_label("opt_null");
            let end_label = self.fresh_label("opt_end");
            self.asm.br_if(nullish, &null_label);
            let (index_reg, index_ty) = self.expression(index)?;
            let element =
                self.index_from_reg(dest, object_reg, &access_ty, index_reg, &index_ty, span)?;
            self.asm.reg(Op::Mov, dest, element.0);
            self.asm.jump(&end_label);
            self.asm.label(&null_label);
            self.asm.const_null(dest);
            self.asm.label(&end_label);
            self.temps = mark + 1;
            return Ok((dest, Ty::Union(vec![element.1, Ty::Null])));
        }
        let (index_reg, index_ty) = self.expression(index)?;
        let element =
            self.index_from_reg(dest, object_reg, &access_ty, index_reg, &index_ty, span)?;
        self.asm.reg(Op::Mov, dest, element.0);
        self.temps = mark + 1;
        Ok((dest, element.1))
    }

    fn index_from_reg(
        &mut self,
        dest: u8,
        object_reg: u8,
        object_ty: &Ty,
        index_reg: u8,
        index_ty: &Ty,
        span: Span,
    ) -> Result<(u8, Ty), Error> {
        match object_ty {
            Ty::Array(element) => {
                self.expect_type(index_ty, &Ty::Int, span, "array index")?;
                self.asm.array_get(dest, object_reg, index_reg);
                Ok((dest, (**element).clone()))
            }
            Ty::Applied { name, args } if name == "Map" => {
                self.asm.map_get(dest, object_reg, index_reg);
                Ok((
                    dest,
                    Ty::Union(vec![args.get(1).cloned().unwrap_or(Ty::Any), Ty::Undefined]),
                ))
            }
            Ty::String | Ty::StringLiteral(_) | Ty::Template(_) => {
                self.expect_type(index_ty, &Ty::Int, span, "string index")?;
                self.asm.reg3(Op::StringByteAt, dest, object_reg, index_reg);
                Ok((dest, Ty::Int))
            }
            Ty::Class(class_name) => {
                self.ensure_class(class_name)?;
                let method = self
                    .operator_named(class_name, "__operator_index")
                    .ok_or_else(|| {
                        Error::new(
                            span,
                            format!("class '{}' does not overload `[]`", class_name),
                        )
                    })?;
                if method.params.len() != 1 {
                    return Err(Error::new(
                        span,
                        "an index operator must take one parameter",
                    ));
                }
                self.check_assign(index_ty, &method.params[0], span, "index")?;
                let index_reg = self.coerce(index_reg, index_ty, &method.params[0])?;
                self.asm.reg(Op::Mov, 0, object_reg);
                self.asm.reg(Op::Mov, 1, index_reg);
                self.asm.call(method.index, 2);
                self.asm.reg(Op::Mov, dest, 0);
                Ok((dest, method.ret))
            }
            other => Err(Error::new(span, format!("cannot index {}", other.name()))),
        }
    }

    fn call(
        &mut self,
        callee: &Expr,
        args: &[CallArg],
        type_args: &[Ty],
        optional: bool,
        span: Span,
    ) -> Result<(u8, Ty), Error> {
        let mark = self.temps;
        let target = self.resolve_target(callee, args, type_args)?;
        match target {
            CallTarget::MapMethod {
                object,
                method,
                args,
            } => self.map_method(object, &method, &args, span),
            CallTarget::ArrayMethod {
                object,
                method,
                args,
            } => self.array_method(object, &method, &args, span),
            CallTarget::Extension {
                info,
                object,
                args,
            } => {
                let mut all = Vec::with_capacity(args.len() + 1);
                all.push(CallArg::Value(object));
                all.extend(args);
                self.direct_call(&info, None, &all, span, mark)
            }
            CallTarget::AsyncMethod {
                object,
                method,
                args,
            } => self.async_method(object, &method, &args, span),
            CallTarget::StringMethod {
                object,
                method,
                args,
            } => self.string_method(object, &method, &args, span),
            CallTarget::EnumConstruct {
                enum_name,
                variant,
                args,
            } => self.enum_construct(&enum_name, &variant, &args, span),
            CallTarget::Method { info, object } => {
                if optional {
                    self.temps = mark;
                    let dest = self.alloc_temp()?;
                    let (object_reg, object_ty) = self.expression(&object)?;
                    let object_ty = self.resolve(&object_ty)?;
                    let nullish = self.alloc_temp()?;
                    self.asm.is_nullish(nullish, object_reg);
                    let null_label = self.fresh_label("opt_null");
                    let end_label = self.fresh_label("opt_end");
                    self.asm.br_if(nullish, &null_label);
                    let _ =
                        self.call_method_into(&info, object_reg, &object_ty, args, span, dest)?;
                    self.asm.jump(&end_label);
                    self.asm.label(&null_label);
                    self.asm.const_null(dest);
                    self.asm.label(&end_label);
                    self.temps = mark + 1;
                    return Ok((dest, Ty::Union(vec![info.ret.clone(), Ty::Null])));
                }
                let (object_reg, object_ty) = self.expression(&object)?;
                let object_ty = self.resolve(&object_ty)?;
                let (dest, ret) =
                    self.call_method(&info, object_reg, &object_ty, args, span, Some(mark))?;
                self.temps = mark + 1;
                Ok((dest, ret))
            }
            CallTarget::Local(info) => {
                if optional {
                    return self.direct_call(&info, None, args, span, mark);
                }
                self.direct_call(&info, None, args, span, mark)
            }
            CallTarget::Import(index) => self.import_call(index, args, span, mark),
            CallTarget::Closure {
                callee,
                params,
                ret,
                is_async,
                dynamic_this,
            } => {
                let receiver = if dynamic_this {
                    receiver_of(&callee)
                } else {
                    None
                };
                if optional {
                    self.temps = mark;
                    let dest = self.alloc_temp()?;
                    let (closure_reg, _) = self.expression(&callee)?;
                    let nullish = self.alloc_temp()?;
                    self.asm.is_nullish(nullish, closure_reg);
                    let null_label = self.fresh_label("opt_null");
                    let end_label = self.fresh_label("opt_end");
                    self.asm.br_if(nullish, &null_label);
                    let this_reg = match &receiver {
                        Some(receiver) => Some(self.expression(receiver)?.0),
                        None => None,
                    };
                    self.call_closure_into(
                        closure_reg,
                        &params,
                        &ret,
                        is_async,
                        dynamic_this,
                        this_reg,
                        args,
                        span,
                        dest,
                    )?;
                    self.asm.jump(&end_label);
                    self.asm.label(&null_label);
                    self.asm.const_null(dest);
                    self.asm.label(&end_label);
                    self.temps = mark + 1;
                    return Ok((dest, Ty::Union(vec![ret, Ty::Null])));
                }
                let (closure_reg, _) = self.expression(&callee)?;
                let this_reg = match &receiver {
                    Some(receiver) => Some(self.expression(receiver)?.0),
                    None => None,
                };
                let (dest, ty) = self.call_closure(
                    closure_reg,
                    &params,
                    &ret,
                    is_async,
                    dynamic_this,
                    this_reg,
                    args,
                    span,
                    Some(mark),
                )?;
                self.temps = mark + 1;
                Ok((dest, ty))
            }
            CallTarget::Dynamic { callee } => self.dynamic_call(&callee, args, span, mark),
        }
    }

    fn dynamic_call(
        &mut self,
        callee: &Expr,
        args: &[CallArg],
        span: Span,
        mark: u8,
    ) -> Result<(u8, Ty), Error> {
        let (closure_reg, _) = self.expression(callee)?;
        let mut registers = Vec::new();
        for arg in args {
            let CallArg::Value(value) = arg else {
                return Err(Error::new(
                    value_span(arg),
                    "spread arguments need a statically known function signature",
                ));
            };
            let (reg, _) = self.expression(value)?;
            registers.push(reg);
        }
        self.temps = mark;
        let dest = self.alloc_temp()?;
        for (index, reg) in registers.iter().enumerate() {
            self.asm.reg(Op::Mov, index as u8, *reg);
        }
        self.asm
            .call_closure(dest, closure_reg, registers.len() as u8);
        self.temps = mark + 1;
        let _ = span;
        Ok((dest, Ty::Any))
    }

    fn resolve_target(
        &mut self,
        callee: &Expr,
        args: &[CallArg],
        type_args: &[Ty],
    ) -> Result<CallTarget, Error> {
        if let Expr::Closure {
            params,
            ret,
            is_async,
            dynamic_this,
            ..
        } = callee
        {
            let params = params
                .iter()
                .map(|param| self.resolve(&param.ty))
                .collect::<Result<Vec<_>, _>>()?;
            let ret = if *ret == Ty::Any {
                Ty::Any
            } else {
                self.resolve(ret)?
            };
            return Ok(CallTarget::Closure {
                callee: callee.clone(),
                params,
                ret,
                is_async: *is_async,
                dynamic_this: *dynamic_this,
            });
        }
        if let Expr::Member {
            object,
            name,
            span: _,
        }
        | Expr::OptionalMember {
            object,
            name,
            span: _,
        } = callee
        {
            // Enum constructor.
            if let Expr::Var(enum_name, _) = object.as_ref()
                && self.ctx.enums.contains_key(enum_name)
            {
                return Ok(CallTarget::EnumConstruct {
                    enum_name: enum_name.clone(),
                    variant: name.clone(),
                    args: args.to_vec(),
                });
            }
            // Method on a class instance.
            if let Some(object_ty) = self.infer_expr_type(object) {
                let object_ty = non_nullish(&object_ty).unwrap_or(object_ty);
                if let Ty::Class(class_name) = &object_ty {
                    self.ensure_class(class_name)?;
                    if let Some(class) = self.ctx.classes.get(class_name.as_str())
                        && let Some(method) = class.methods.get(name)
                    {
                        return Ok(CallTarget::Method {
                            info: method.clone(),
                            object: (**object).clone(),
                        });
                    }
                }
                if let Ty::Applied { name: map_name, .. } = &object_ty
                    && map_name == "Map"
                {
                    return Ok(CallTarget::MapMethod {
                        object: (**object).clone(),
                        method: name.clone(),
                        args: args.to_vec(),
                    });
                }
                if matches!(object_ty, Ty::Applied { ref name, .. } if name == "Task" || name == "Promise")
                {
                    return Ok(CallTarget::AsyncMethod {
                        object: (**object).clone(),
                        method: name.clone(),
                        args: args.to_vec(),
                    });
                }
                if matches!(
                    object_ty,
                    Ty::String | Ty::StringLiteral(_) | Ty::Template(_)
                ) {
                    return Ok(CallTarget::StringMethod {
                        object: (**object).clone(),
                        method: name.clone(),
                        args: args.to_vec(),
                    });
                }
                if matches!(object_ty, Ty::Array(_))
                    && matches!(name.as_str(), "push" | "pop" | "shift" | "unshift")
                {
                    return Ok(CallTarget::ArrayMethod {
                        object: (**object).clone(),
                        method: name.clone(),
                        args: args.to_vec(),
                    });
                }
                // Extension method: `value.name(args)` is equivalent to
                // `name(value, args)` when a free function accepts the
                // receiver as its first parameter.
                if let Some(info) = self.ctx.functions.get(name).cloned()
                    && let Some(receiver) = info.params.first()
                    && self.types.assignable(&object_ty, receiver).is_ok()
                {
                    return Ok(CallTarget::Extension {
                        info,
                        object: (**object).clone(),
                        args: args.to_vec(),
                    });
                }
            }
        }

        // Function-valued local or field.
        if let Some(function_ty) = self.infer_expr_type(callee) {
            let function_ty = non_nullish(&function_ty).unwrap_or(function_ty);
            if let Ty::Function {
                params,
                ret,
                dynamic_this,
            } = function_ty
            {
                return Ok(CallTarget::Closure {
                    callee: callee.clone(),
                    params,
                    ret: *ret,
                    is_async: false,
                    dynamic_this,
                });
            }
        }

        // A dynamic function value (for example the result of a decorator)
        // can be called without a static signature.
        if matches!(self.infer_expr_type(callee), Some(Ty::Any)) {
            return Ok(CallTarget::Dynamic {
                callee: callee.clone(),
            });
        }

        if let Some(path) = callee_path(callee) {
            if path.len() == 1 {
                let name = &path[0];
                if self.ctx.generic_functions.contains_key(name)
                    && let Some(info) =
                        self.specialize_generic(name, type_args, args, callee.span())?
                {
                    return Ok(CallTarget::Local(info));
                }
                if self.ctx.functions.contains_key(name) {
                    return Ok(CallTarget::Local(self.ctx.functions[name].clone()));
                }
                if let Some(index) = self.ctx.imports.named.get(name) {
                    return Ok(CallTarget::Import(*index));
                }
                if let Some(index) = self.ctx.imports.linker.get(name) {
                    return Ok(CallTarget::Import(*index));
                }
                if abi::resolve_linker(name).is_some() {
                    let index = self.add_linker(name)?;
                    return Ok(CallTarget::Import(index));
                }
            } else if path.len() == 2 {
                if self.ctx.namespaces.contains(&path[0]) {
                    let name = &path[1];
                    if self.ctx.generic_functions.contains_key(name)
                        && let Some(info) =
                            self.specialize_generic(name, type_args, args, callee.span())?
                    {
                        return Ok(CallTarget::Local(info));
                    }
                    if let Some(function) = self.ctx.functions.get(name).cloned() {
                        return Ok(CallTarget::Local(function.clone()));
                    }
                    return Err(Error::new(
                        callee.span(),
                        format!("namespace '{}' has no function '{name}'", path[0]),
                    ));
                }
                if self.ctx.imports.user_namespaces.contains(&path[0]) {
                    let name = &path[1];
                    if self.ctx.generic_functions.contains_key(name)
                        && let Some(info) =
                            self.specialize_generic(name, type_args, args, callee.span())?
                    {
                        return Ok(CallTarget::Local(info));
                    }
                    if let Some(function) = self.ctx.functions.get(name).cloned() {
                        return Ok(CallTarget::Local(function.clone()));
                    }
                    return Err(Error::new(
                        callee.span(),
                        format!(
                            "user module namespace '{}' has no function '{name}'",
                            path[0]
                        ),
                    ));
                }
                if let Some(module) = self.ctx.imports.namespaces.get(&path[0]).cloned() {
                    let index = self.resolve_interface(&module, &path[1], callee.span())?;
                    return Ok(CallTarget::Import(index));
                }
                let full = path.join(".");
                if let Some(index) = self.ctx.imports.linker.get(&full) {
                    return Ok(CallTarget::Import(*index));
                }
                if abi::resolve_linker(&full).is_some() {
                    let index = self.add_linker(&full)?;
                    return Ok(CallTarget::Import(index));
                }
            } else {
                let full = path.join(".");
                if let Some(index) = self.ctx.imports.linker.get(&full) {
                    return Ok(CallTarget::Import(*index));
                }
                if abi::resolve_linker(&full).is_some() {
                    let index = self.add_linker(&full)?;
                    return Ok(CallTarget::Import(index));
                }
            }
        }

        Err(Error::new(
            callee.span(),
            "cannot resolve call target; import the function or use a function value",
        ))
    }

    fn specialize_generic(
        &mut self,
        name: &str,
        type_args: &[Ty],
        args: &[CallArg],
        span: Span,
    ) -> Result<Option<FunctionInfo>, Error> {
        let Some(decl) = self.ctx.generic_functions.get(name).cloned() else {
            return Ok(None);
        };
        let concrete = if type_args.is_empty() {
            self.infer_generic_arguments(&decl, args, span)?
        } else {
            type_args
                .iter()
                .map(|ty| self.resolve(ty))
                .collect::<Result<Vec<_>, _>>()?
        };
        if concrete.len() != decl.type_params.len() {
            return Err(Error::new(
                span,
                format!(
                    "generic function '{}' needs {} type arguments, got {}",
                    name,
                    decl.type_params.len(),
                    concrete.len()
                ),
            ));
        }
        let key = specialization_key(name, &concrete);
        if let Some(info) = self.ctx.functions.get(&key) {
            return Ok(Some(info.clone()));
        }
        let mut env = BTreeMap::new();
        for (param, arg) in decl.type_params.iter().zip(&concrete) {
            env.insert(param.clone(), arg.clone());
        }
        let params = resolve_params(self.types, &decl.params, &env)?;
        let ret = self.types.resolve_with(&decl.ret, &env)?;
        let signature = self
            .ctx
            .builder
            .type_function(&avm_types(&params), avm_result(&ret));
        let index = self.ctx.builder.function(signature, REGISTER_COUNT);
        let info = FunctionInfo {
            index,
            params,
            required: required_params(&decl.params),
            rest: decl.params.last().map(|param| param.rest).unwrap_or(false),
            ret,
            is_async: decl.is_async,
        };
        self.ctx.functions.insert(key.clone(), info.clone());
        self.ctx.specialization_envs.insert(key.clone(), env);
        let mut specialization = decl;
        let mut next = self.ctx.next_closure_id;
        renumber_closures(&mut specialization, &mut next);
        self.ctx.next_closure_id = next;
        self.ctx
            .specialization_decls
            .insert(key.clone(), specialization);
        self.ctx.pending_specializations.push(key);
        Ok(Some(info))
    }

    fn infer_generic_arguments(
        &self,
        decl: &Function,
        args: &[CallArg],
        span: Span,
    ) -> Result<Vec<Ty>, Error> {
        let params: BTreeSet<String> = decl.type_params.iter().cloned().collect();
        let mut bounds = BTreeMap::new();
        for (param, arg) in decl.params.iter().zip(args) {
            let CallArg::Value(value) = arg else {
                continue;
            };
            if let Some(actual) = self.infer_expr_type(value) {
                unify_type(&param.ty, &actual, &params, &mut bounds);
            }
        }
        let mut resolved = Vec::new();
        for name in &decl.type_params {
            match bounds.get(name) {
                Some(value) => resolved.push(value.clone()),
                None => {
                    return Err(Error::new(
                        span,
                        format!("cannot infer type argument '{name}'; write it explicitly"),
                    ));
                }
            }
        }
        Ok(resolved)
    }

    fn add_linker(&mut self, path: &str) -> Result<usize, Error> {
        let symbol = abi::resolve_linker(path)
            .ok_or_else(|| Error::plain(format!("the Aster target does not provide '{path}'")))?;
        let entry = ResolvedImport {
            interface: symbol.interface.to_string(),
            method: symbol.method.to_string(),
            params: vec![Ty::Any; symbol.params],
            ret: host_result_ty(symbol.result),
            permission: symbol.permission,
        };
        let index = self.ctx.imports.add(&mut self.ctx.builder, entry)?;
        self.ctx.imports.linker.insert(path.to_string(), index);
        Ok(index)
    }

    fn resolve_interface(
        &mut self,
        module: &str,
        method: &str,
        span: Span,
    ) -> Result<usize, Error> {
        let entry = {
            let interface = self
                .sdk
                .interface(module)
                .ok_or_else(|| Error::new(span, format!("unknown SDK module '{module}'")))?;
            let function = interface.functions.get(method).ok_or_else(|| {
                Error::new(
                    span,
                    format!("module '{module}' has no function '{method}'"),
                )
            })?;
            let (params, ret, permission) =
                resolve_sdk_function(interface, function, self.types, span)?;
            ResolvedImport {
                interface: interface.interface.clone(),
                method: function.name.clone(),
                params,
                ret,
                permission,
            }
        };
        self.ctx.imports.add(&mut self.ctx.builder, entry)
    }

    fn direct_call(
        &mut self,
        info: &FunctionInfo,
        _object: Option<u8>,
        args: &[CallArg],
        span: Span,
        mark: u8,
    ) -> Result<(u8, Ty), Error> {
        let registers = self.prepare_args(args, &info.params, info.required, info.rest, span)?;
        for (index, reg) in registers.iter().enumerate() {
            self.asm.reg(Op::Mov, index as u8, *reg);
        }
        if info.is_async {
            let dest = self.alloc_temp()?;
            self.asm.spawn(dest, info.index, registers.len() as u8);
            self.temps = mark + 1;
            return Ok((
                dest,
                Ty::Applied {
                    name: "Task".to_string(),
                    args: vec![info.ret.clone()],
                },
            ));
        }
        self.asm.call(info.index, registers.len() as u8);
        self.temps = mark;
        let dest = self.alloc_temp()?;
        if !info.ret.is_unit() {
            self.asm.reg(Op::Mov, dest, 0);
        }
        Ok((dest, info.ret.clone()))
    }

    fn call_method(
        &mut self,
        info: &MethodInfo,
        object_reg: u8,
        object_ty: &Ty,
        args: &[CallArg],
        span: Span,
        mark: Option<u8>,
    ) -> Result<(u8, Ty), Error> {
        if let Some(mark) = mark {
            self.temps = mark;
        }
        let dest = self.alloc_temp()?;
        let ret = self.call_method_into(info, object_reg, object_ty, args, span, dest)?;
        Ok((dest, ret))
    }

    fn call_method_into(
        &mut self,
        info: &MethodInfo,
        object_reg: u8,
        _object_ty: &Ty,
        args: &[CallArg],
        span: Span,
        dest: u8,
    ) -> Result<Ty, Error> {
        let registers = self.prepare_args(args, &info.params, info.required, info.rest, span)?;
        self.asm.reg(Op::Mov, 0, object_reg);
        for (index, reg) in registers.iter().enumerate() {
            self.asm.reg(Op::Mov, (index + 1) as u8, *reg);
        }
        self.asm.call(info.index, (registers.len() + 1) as u8);
        if !info.ret.is_unit() {
            self.asm.reg(Op::Mov, dest, 0);
        }
        Ok(info.ret.clone())
    }

    fn import_call(
        &mut self,
        index: usize,
        args: &[CallArg],
        span: Span,
        mark: u8,
    ) -> Result<(u8, Ty), Error> {
        let entry = self.ctx.imports.entry(index).clone();
        let registers = self.prepare_args(args, &entry.params, entry.params.len(), false, span)?;
        for (arg, reg) in registers.iter().enumerate() {
            self.asm.reg(Op::Mov, arg as u8, *reg);
        }
        self.asm.call_import(index as u32, registers.len() as u8);
        self.temps = mark;
        let dest = self.alloc_temp()?;
        if !entry.ret.is_unit() {
            self.asm.reg(Op::Mov, dest, 0);
        }
        Ok((dest, entry.ret))
    }

    #[allow(clippy::too_many_arguments)]
    fn call_closure(
        &mut self,
        closure_reg: u8,
        params: &[Ty],
        ret: &Ty,
        is_async: bool,
        dynamic_this: bool,
        this_reg: Option<u8>,
        args: &[CallArg],
        span: Span,
        mark: Option<u8>,
    ) -> Result<(u8, Ty), Error> {
        if let Some(mark) = mark {
            self.temps = mark;
        }
        let dest = self.alloc_temp()?;
        let ty = self.call_closure_into(
            closure_reg,
            params,
            ret,
            is_async,
            dynamic_this,
            this_reg,
            args,
            span,
            dest,
        )?;
        Ok((dest, ty))
    }

    #[allow(clippy::too_many_arguments)]
    fn call_closure_into(
        &mut self,
        closure_reg: u8,
        params: &[Ty],
        ret: &Ty,
        is_async: bool,
        dynamic_this: bool,
        this_reg: Option<u8>,
        args: &[CallArg],
        span: Span,
        dest: u8,
    ) -> Result<Ty, Error> {
        let registers = self.prepare_args(args, params, params.len(), false, span)?;
        let offset = if dynamic_this { 1 } else { 0 };
        if dynamic_this {
            let this_reg = match this_reg {
                Some(reg) => reg,
                None => {
                    let reg = self.alloc_temp()?;
                    self.asm.const_unit(reg);
                    reg
                }
            };
            self.asm.reg(Op::Mov, 0, this_reg);
        }
        for (index, reg) in registers.iter().enumerate() {
            self.asm.reg(Op::Mov, (index + offset) as u8, *reg);
        }
        let argc = (registers.len() + offset) as u8;
        if is_async {
            self.asm.spawn_closure(dest, closure_reg, argc);
            Ok(Ty::Applied {
                name: "Task".to_string(),
                args: vec![ret.clone()],
            })
        } else {
            self.asm.call_closure(dest, closure_reg, argc);
            Ok(ret.clone())
        }
    }

    fn prepare_args(
        &mut self,
        args: &[CallArg],
        params: &[Ty],
        required: usize,
        has_rest: bool,
        span: Span,
    ) -> Result<Vec<u8>, Error> {
        if args.len() < required {
            return Err(Error::new(
                span,
                format!(
                    "function takes at least {required} arguments but {} were supplied",
                    args.len()
                ),
            ));
        }
        if !has_rest && args.len() > params.len() {
            return Err(Error::new(
                span,
                format!(
                    "function takes {} arguments but {} were supplied",
                    params.len(),
                    args.len()
                ),
            ));
        }
        let fixed = if has_rest {
            params.len().saturating_sub(1)
        } else {
            params.len()
        };
        let mut registers = Vec::new();
        for (index, arg) in args.iter().enumerate() {
            let CallArg::Value(value) = arg else {
                return Err(Error::new(
                    value_span(arg),
                    "call spread needs an explicit array; expand it with rest parameters",
                ));
            };
            let (reg, ty) = self.expression(value)?;
            let expected = if index < fixed {
                params[index].clone()
            } else if has_rest {
                match params.last() {
                    Some(Ty::Array(element)) => (**element).clone(),
                    _ => Ty::Any,
                }
            } else {
                return Err(Error::new(
                    value.span(),
                    "too many arguments for this function",
                ));
            };
            self.check_assign(
                &ty,
                &expected,
                value.span(),
                &format!("argument {}", index + 1),
            )?;
            let coerced = self.coerce(reg, &ty, &expected)?;
            registers.push(coerced);
        }
        Ok(registers)
    }

    fn async_method(
        &mut self,
        object: Expr,
        method: &str,
        args: &[CallArg],
        span: Span,
    ) -> Result<(u8, Ty), Error> {
        if !args.is_empty() {
            return Err(Error::new(
                span,
                format!("Task.{method} does not take arguments"),
            ));
        }
        let mark = self.temps;
        let dest = self.alloc_temp()?;
        let (object_reg, _) = self.expression(&object)?;
        match method {
            "cancel" => self.asm.cancel_task(dest, object_reg),
            "isCancelled" => self.asm.is_task_cancelled(dest, object_reg),
            other => return Err(Error::new(span, format!("Task has no method '{other}'"))),
        }
        self.temps = mark + 1;
        Ok((dest, Ty::Bool))
    }

    fn string_method(
        &mut self,
        object: Expr,
        method: &str,
        args: &[CallArg],
        span: Span,
    ) -> Result<(u8, Ty), Error> {
        let mark = self.temps;
        match method {
            "toString" => {
                if !args.is_empty() {
                    return Err(Error::new(span, "string.toString takes no arguments"));
                }
                // Allocate the destination before evaluating the receiver so
                // the result stays at `mark`; callers assume exactly one live
                // temporary and reset `temps` to `mark + 1`.
                let dest = self.alloc_temp()?;
                let (reg, _) = self.expression(&object)?;
                self.asm.reg(Op::Mov, dest, reg);
                self.temps = mark + 1;
                Ok((dest, Ty::String))
            }
            "substring" | "slice" => {
                if args.is_empty() || args.len() > 2 {
                    return Err(Error::new(
                        span,
                        format!("string.{method} takes a start and optional end index"),
                    ));
                }
                // Reserve the result register first. If it were allocated
                // after the receiver and index temporaries, resetting `temps`
                // to `mark + 1` would leave the result above the live range
                // and the next expression could overwrite it. That silently
                // turned `head + tail` into `tail + tail` for two adjacent
                // substring calls.
                let dest = self.alloc_temp()?;
                let (object_reg, object_ty) = self.expression(&object)?;
                if !matches!(
                    self.resolve(&object_ty)?,
                    Ty::String | Ty::StringLiteral(_) | Ty::Template(_)
                ) {
                    return Err(Error::new(span, "string method called on a non-string"));
                }
                let length = self.alloc_temp()?;
                self.asm.string_len(length, object_reg);
                let mut bounds = [0u8; 2];
                let mut count = 0;
                for arg in args {
                    let CallArg::Value(value) = arg else {
                        return Err(Error::new(
                            span,
                            "string methods do not take spread arguments",
                        ));
                    };
                    let (reg, ty) = self.expression(value)?;
                    self.check_assign(&ty, &Ty::Int, value.span(), "string index")?;
                    bounds[count] = self.coerce(reg, &ty, &Ty::Int)?;
                    count += 1;
                }
                let start = bounds[0];
                let end = if count == 2 { bounds[1] } else { length };
                self.asm.string_slice(dest, object_reg, start, end);
                self.temps = mark + 1;
                Ok((dest, Ty::String))
            }
            other => Err(Error::new(span, format!("string has no method '{other}'"))),
        }
    }

    fn array_method(
        &mut self,
        object: Expr,
        method: &str,
        args: &[CallArg],
        span: Span,
    ) -> Result<(u8, Ty), Error> {
        let mark = self.temps;
        let (object_reg, object_ty) = self.expression(&object)?;
        let element = match self.resolve(&object_ty)? {
            Ty::Array(element) => *element,
            _ => Ty::Any,
        };
        match method {
            "push" | "unshift" => {
                if args.len() != 1 {
                    return Err(Error::new(
                        span,
                        format!("array.{method} takes exactly one value"),
                    ));
                }
                let CallArg::Value(value) = &args[0] else {
                    return Err(Error::new(span, "array methods do not take spread arguments"));
                };
                let (value_reg, _) = self.expression(value)?;
                let dest = self.alloc_temp()?;
                if method == "push" {
                    self.asm.array_push(dest, object_reg, value_reg);
                } else {
                    self.asm.array_unshift(dest, object_reg, value_reg);
                }
                self.temps = mark + 1;
                Ok((dest, Ty::Int))
            }
            "pop" | "shift" => {
                if !args.is_empty() {
                    return Err(Error::new(span, format!("array.{method} takes no arguments")));
                }
                let dest = self.alloc_temp()?;
                if method == "pop" {
                    self.asm.array_pop(dest, object_reg);
                } else {
                    self.asm.array_shift(dest, object_reg);
                }
                self.temps = mark + 1;
                Ok((dest, Ty::Union(vec![element, Ty::Undefined])))
            }
            other => Err(Error::new(span, format!("array has no method '{other}'"))),
        }
    }

    fn map_method(
        &mut self,
        object: Expr,
        method: &str,
        args: &[CallArg],
        span: Span,
    ) -> Result<(u8, Ty), Error> {
        let mark = self.temps;
        let dest = self.alloc_temp()?;
        let (object_reg, object_ty) = self.expression(&object)?;
        let object_ty = self.resolve(&object_ty)?;
        let (key_ty, value_ty) = match &object_ty {
            Ty::Applied { name, args } if name == "Map" => (
                args.first().cloned().unwrap_or(Ty::Any),
                args.get(1).cloned().unwrap_or(Ty::Any),
            ),
            _ => (Ty::Any, Ty::Any),
        };
        let mut values = Vec::new();
        for arg in args {
            match arg {
                CallArg::Value(value) => values.push(self.expression(value)?),
                CallArg::Spread(value, _) => {
                    let _ = value;
                    return Err(Error::new(span, "map methods do not take spread arguments"));
                }
            }
        }
        match method {
            "get" => {
                if values.len() != 1 {
                    return Err(Error::new(span, "Map.get takes one argument"));
                }
                if let Some((_, ty)) = values.first() {
                    self.check_assign(ty, &key_ty, span, "Map key")?;
                }
                self.asm.map_get(dest, object_reg, values[0].0);
                self.temps = mark + 1;
                Ok((dest, Ty::Union(vec![value_ty, Ty::Undefined])))
            }
            "set" => {
                if values.len() != 2 {
                    return Err(Error::new(span, "Map.set takes two arguments"));
                }
                self.asm.map_set(object_reg, values[0].0, values[1].0);
                let unit = self.alloc_temp()?;
                self.asm.const_unit(unit);
                self.temps = mark + 1;
                Ok((unit, Ty::Unit))
            }
            "has" => {
                if values.len() != 1 {
                    return Err(Error::new(span, "Map.has takes one argument"));
                }
                self.asm.map_has(dest, object_reg, values[0].0);
                self.temps = mark + 1;
                Ok((dest, Ty::Bool))
            }
            "delete" => {
                if values.len() != 1 {
                    return Err(Error::new(span, "Map.delete takes one argument"));
                }
                self.asm.map_delete(dest, object_reg, values[0].0);
                self.temps = mark + 1;
                Ok((dest, Ty::Bool))
            }
            other => Err(Error::new(span, format!("Map has no method '{other}'"))),
        }
    }

    fn enum_construct(
        &mut self,
        enum_name: &str,
        variant_name: &str,
        args: &[CallArg],
        span: Span,
    ) -> Result<(u8, Ty), Error> {
        let info = self
            .ctx
            .enums
            .get(enum_name)
            .cloned()
            .ok_or_else(|| Error::new(span, format!("unknown enum '{enum_name}'")))?;
        let variant = info.variants.get(variant_name).cloned().ok_or_else(|| {
            Error::new(
                span,
                format!("enum '{enum_name}' has no variant '{variant_name}'"),
            )
        })?;
        if variant.payload.is_empty() {
            if !args.is_empty() {
                return Err(Error::new(span, "this enum variant has no payload"));
            }
            let dest = self.alloc_temp()?;
            self.asm.const_i32(dest, variant.ordinal);
            return Ok((dest, Ty::Enum(enum_name.to_string())));
        }
        if args.len() != variant.payload.len() {
            return Err(Error::new(
                span,
                format!(
                    "variant '{variant_name}' takes {} values but {} were supplied",
                    variant.payload.len(),
                    args.len()
                ),
            ));
        }
        let mark = self.temps;
        let dest = self.alloc_temp()?;
        let type_index = self.ctx.struct_type(1 + variant.payload.len())?;
        self.asm.struct_new(dest, type_index);
        let tag = self.alloc_temp()?;
        self.asm.const_i32(tag, variant.ordinal);
        self.asm.struct_set(dest, tag, 0);
        for (index, (arg, expected)) in args.iter().zip(&variant.payload).enumerate() {
            let CallArg::Value(value) = arg else {
                return Err(Error::new(
                    span,
                    "enum payloads do not take spread arguments",
                ));
            };
            let (reg, ty) = self.expression(value)?;
            self.check_assign(&ty, expected, value.span(), "enum payload")?;
            let reg = self.coerce(reg, &ty, expected)?;
            self.asm.struct_set(dest, reg, (index + 1) as u16);
        }
        self.temps = mark + 1;
        Ok((dest, Ty::Enum(enum_name.to_string())))
    }

    fn new_expression(
        &mut self,
        callee: &Expr,
        args: &[CallArg],
        type_args: &[Ty],
        span: Span,
    ) -> Result<(u8, Ty), Error> {
        if let Expr::Var(name, _) = callee {
            if name == "Map" {
                let dest = self.alloc_temp()?;
                self.asm.map_new(dest);
                let args = if type_args.len() == 2 {
                    vec![self.resolve(&type_args[0])?, self.resolve(&type_args[1])?]
                } else {
                    vec![Ty::Any, Ty::Any]
                };
                return Ok((
                    dest,
                    Ty::Applied {
                        name: "Map".to_string(),
                        args,
                    },
                ));
            }
            if let Some(class) = self.ctx.class_decls.get(name).cloned() {
                let runtime_name = if class.type_params.is_empty() {
                    name.clone()
                } else {
                    let concrete = if type_args.is_empty() {
                        match &class.constructor {
                            Some(constructor) => {
                                let mut constructor = constructor.clone();
                                constructor.type_params = class.type_params.clone();
                                self.infer_generic_arguments(&constructor, args, span)?
                            }
                            None => {
                                return Err(Error::new(
                                    span,
                                    format!(
                                        "cannot infer type arguments for generic class '{}'; write them explicitly",
                                        name
                                    ),
                                ));
                            }
                        }
                    } else {
                        type_args
                            .iter()
                            .map(|ty| self.resolve(ty))
                            .collect::<Result<Vec<_>, _>>()?
                    };
                    if concrete.len() != class.type_params.len() {
                        return Err(Error::new(
                            span,
                            format!(
                                "generic class '{}' needs {} type arguments, got {}",
                                name,
                                class.type_params.len(),
                                concrete.len()
                            ),
                        ));
                    }
                    let ty = self.types.specialize_class(name, &concrete)?;
                    let Ty::Class(runtime_name) = ty else {
                        return Err(Error::plain("class specialisation did not produce a class"));
                    };
                    self.ensure_class(&runtime_name)?;
                    runtime_name
                };
                if let Some(info) = self.ctx.classes.get(&runtime_name).cloned() {
                    let local_mark = self.temps;
                    let registers = self.prepare_args(
                        args,
                        &info.new_params,
                        info.new_required,
                        info.new_rest,
                        span,
                    )?;
                    for (index, reg) in registers.iter().enumerate() {
                        self.asm.reg(Op::Mov, index as u8, *reg);
                    }
                    self.asm.call(info.new_function, registers.len() as u8);
                    self.temps = local_mark;
                    let dest = self.alloc_temp()?;
                    self.asm.reg(Op::Mov, dest, 0);
                    return Ok((dest, Ty::Class(runtime_name)));
                }
            }
        }
        Err(Error::new(span, "`new` needs a class name or `Map`"))
    }

    fn ternary(
        &mut self,
        condition: &Expr,
        then_value: &Expr,
        else_value: &Expr,
    ) -> Result<(u8, Ty), Error> {
        let mark = self.temps;
        let dest = self.alloc_temp()?;
        let (condition_reg, condition_ty) = self.expression(condition)?;
        self.expect_type(
            &condition_ty,
            &Ty::Bool,
            condition.span(),
            "ternary condition",
        )?;
        let else_label = self.fresh_label("ternary_else");
        let end_label = self.fresh_label("ternary_end");
        self.asm.br_if_not(condition_reg, &else_label);
        let (then_reg, then_ty) = self.expression(then_value)?;
        self.asm.reg(Op::Mov, dest, then_reg);
        self.asm.jump(&end_label);
        self.asm.label(&else_label);
        let (else_reg, else_ty) = self.expression(else_value)?;
        self.asm.reg(Op::Mov, dest, else_reg);
        self.asm.label(&end_label);
        let ty = if then_ty == else_ty {
            then_ty
        } else {
            self.resolve(&Ty::Union(vec![then_ty, else_ty]))?
        };
        self.temps = mark + 1;
        Ok((dest, ty))
    }

    fn closure(&mut self, id: usize) -> Result<(u8, Ty), Error> {
        let mut info = self
            .ctx
            .closures
            .get(&id)
            .cloned()
            .ok_or_else(|| Error::plain(format!("unknown closure {id}")))?;
        let with_captures = self.with_stack.clone();
        for (name, _) in &with_captures {
            if !info.captures.contains(name) {
                info.captures.push(name.clone());
            }
        }
        let mut capture_types = BTreeMap::new();
        for name in &info.captures {
            let var = self.lookup_optional(name).ok_or_else(|| {
                Error::plain(format!(
                    "closure capture '{name}' is not in scope at its creation site"
                ))
            })?;
            if !var.boxed {
                return Err(Error::plain(format!(
                    "closure capture '{name}' is not boxed; this is a compiler bug"
                )));
            }
            capture_types.insert(name.clone(), var.ty.clone());
        }
        if let Some(entry) = self.ctx.closures.get_mut(&id) {
            entry.captures = info.captures.clone();
            entry.capture_types = capture_types;
            entry.with_captures = with_captures;
        }
        let mark = self.temps;
        let dest = self.alloc_temp()?;
        let length = self.alloc_temp()?;
        self.asm.const_i32(length, info.captures.len() as i32);
        let env = self.alloc_temp()?;
        self.asm.array_new(env, length, 0);
        let prepared_end = self.temps;
        for (index, name) in info.captures.iter().enumerate() {
            let var = self.lookup_optional(name).expect("capture exists");
            let index_reg = self.alloc_temp()?;
            self.asm.const_i32(index_reg, index as i32);
            self.asm.array_set(env, index_reg, var.reg);
            self.temps = prepared_end;
        }
        self.asm.closure_new(dest, env, info.function_index);
        let params = info
            .params
            .iter()
            .map(|param| self.resolve(&param.ty))
            .collect::<Result<Vec<_>, _>>()?;
        let ret = if info.ret == Ty::Any {
            Ty::Any
        } else {
            self.resolve(&info.ret)?
        };
        self.temps = mark + 1;
        Ok((
            dest,
            Ty::Function {
                params,
                ret: Box::new(ret),
                dynamic_this: info.dynamic_this,
            },
        ))
    }

    fn nullish(&mut self, left: &Expr, right: &Expr) -> Result<(u8, Ty), Error> {
        let mark = self.temps;
        let dest = self.alloc_temp()?;
        let (left_reg, left_ty) = self.expression(left)?;
        let nullish = self.alloc_temp()?;
        self.asm.is_nullish(nullish, left_reg);
        let else_label = self.fresh_label("nullish_right");
        let end_label = self.fresh_label("nullish_end");
        self.asm.br_if(nullish, &else_label);
        self.asm.reg(Op::Mov, dest, left_reg);
        self.asm.jump(&end_label);
        self.asm.label(&else_label);
        let (right_reg, right_ty) = self.expression(right)?;
        self.asm.reg(Op::Mov, dest, right_reg);
        self.asm.label(&end_label);
        let ty = self.resolve(&nullish_result(&left_ty, &right_ty))?;
        self.temps = mark + 1;
        Ok((dest, ty))
    }

    fn unary(&mut self, op: UnaryOp, value: &Expr, span: Span) -> Result<(u8, Ty), Error> {
        let mark = self.temps;
        let dest = self.alloc_temp()?;
        let (reg, ty) = self.expression(value)?;
        if let Ty::Class(class_name) = &ty {
            let class_name = class_name.clone();
            self.ensure_class(&class_name)?;
            let name = match op {
                UnaryOp::Neg => "__operator_neg",
                UnaryOp::Not => "__operator_not",
                UnaryOp::BitNot => "__operator_bitnot",
            };
            if let Some(method) = self.operator_named(&class_name, name) {
                if !method.params.is_empty() {
                    return Err(Error::new(
                        span,
                        "a unary operator overload must take no parameters",
                    ));
                }
                self.asm.reg(Op::Mov, 0, reg);
                self.asm.call(method.index, 1);
                self.asm.reg(Op::Mov, dest, 0);
                self.temps = mark + 1;
                return Ok((dest, method.ret));
            }
        }
        match op {
            UnaryOp::Neg => match ty {
                Ty::Int => {
                    let zero = self.alloc_temp()?;
                    self.asm.const_i32(zero, 0);
                    self.asm.reg3(Op::I32Sub, dest, zero, reg);
                }
                Ty::Long => {
                    let zero = self.alloc_temp()?;
                    self.asm.const_i64(zero, 0);
                    self.asm.reg3(Op::I64Sub, dest, zero, reg);
                }
                Ty::Float => {
                    self.asm.reg(Op::F64Neg, dest, reg);
                }
                other => {
                    return Err(Error::new(span, format!("cannot negate {}", other.name())));
                }
            },
            UnaryOp::Not => {
                self.expect_type(&ty, &Ty::Bool, span, "`!` operand")?;
                self.bool_not(dest, reg)?;
            }
            UnaryOp::BitNot => match ty {
                Ty::Int => {
                    let all = self.alloc_temp()?;
                    self.asm.const_i32(all, -1);
                    self.asm.reg3(Op::I32Xor, dest, reg, all);
                }
                Ty::Long => {
                    let all = self.alloc_temp()?;
                    self.asm.const_i64(all, -1);
                    self.asm.reg3(Op::I64Xor, dest, reg, all);
                }
                other => {
                    return Err(Error::new(
                        span,
                        format!("cannot bitwise-negate {}", other.name()),
                    ));
                }
            },
        }
        let _ = span;
        self.temps = mark + 1;
        Ok((dest, ty))
    }

    fn delete(&mut self, target: &Expr) -> Result<(u8, Ty), Error> {
        let mark = self.temps;
        let dest = self.alloc_temp()?;
        match target {
            Expr::Member { object, name, span } => {
                let (object_reg, object_ty) = self.expression(object)?;
                let object_ty = self.resolve(&object_ty)?;
                let (index, _) = self.field(&object_ty, name, *span)?;
                let unit = self.alloc_temp()?;
                self.asm.const_unit(unit);
                self.asm.struct_set(object_reg, unit, index as u16);
                self.const_bool(dest, true)?;
            }
            Expr::Index {
                object,
                index,
                span,
            } => {
                let (object_reg, object_ty) = self.expression(object)?;
                let object_ty = self.resolve(&object_ty)?;
                let (index_reg, index_ty) = self.expression(index)?;
                match &object_ty {
                    Ty::Applied { name, .. } if name == "Map" => {
                        self.asm.map_delete(dest, object_reg, index_reg);
                    }
                    Ty::Array(_) => {
                        self.expect_type(&index_ty, &Ty::Int, *span, "array index")?;
                        let unit = self.alloc_temp()?;
                        self.asm.const_unit(unit);
                        self.asm.array_set(object_reg, index_reg, unit);
                        self.const_bool(dest, true)?;
                    }
                    other => {
                        return Err(Error::new(
                            *span,
                            format!("cannot delete from {}", other.name()),
                        ));
                    }
                }
            }
            other => {
                return Err(Error::new(
                    other.span(),
                    "`delete` needs an object field or collection entry",
                ));
            }
        }
        self.temps = mark + 1;
        Ok((dest, Ty::Bool))
    }

    fn compile_with(&mut self, object: &Expr, body: &Block) -> Result<(), Error> {
        let (object_reg, object_ty) = self.expression(object)?;
        let object_ty = self.resolve(&object_ty)?;
        let local_mark = self.next_local;
        let type_index = self.ctx.struct_type(1)?;
        let box_reg = self.alloc_local()?;
        self.asm.struct_new(box_reg, type_index);
        self.asm.struct_set(box_reg, object_reg, 0);
        let name = format!("__{}", self.fresh_label("with"));
        self.scopes.push(BTreeMap::new());
        self.define(
            &name,
            Var {
                reg: box_reg,
                ty: object_ty.clone(),
                mutable: false,
                boxed: true,
            },
        )?;
        self.with_stack.push((name, object_ty));
        let result = self.compile_block(body);
        self.with_stack.pop();
        self.scopes.pop();
        self.next_local = local_mark;
        result
    }

    fn compile_logical_assign(
        &mut self,
        target: &Expr,
        op: BinaryOp,
        value: &Expr,
        span: Span,
    ) -> Result<(), Error> {
        let mark = self.temps;
        let mut prepared = self.prepare_target(target)?;
        let (current, current_ty) = self.read_prepared(&prepared)?;
        let skip = self.fresh_label("logical_assign_skip");
        let end = self.fresh_label("logical_assign_end");
        match op {
            BinaryOp::And => {
                self.expect_type(&current_ty, &Ty::Bool, span, "&&= target")?;
                self.asm.br_if_not(current, &skip);
                let (reg, ty) = self.expression(value)?;
                self.expect_type(&ty, &Ty::Bool, value.span(), "&&= value")?;
                self.write_prepared(&mut prepared, reg)?;
            }
            BinaryOp::Or => {
                self.expect_type(&current_ty, &Ty::Bool, span, "||= target")?;
                self.asm.br_if(current, &skip);
                let (reg, ty) = self.expression(value)?;
                self.expect_type(&ty, &Ty::Bool, value.span(), "||= value")?;
                self.write_prepared(&mut prepared, reg)?;
            }
            BinaryOp::Nullish => {
                let nullish = self.alloc_temp()?;
                self.asm.is_nullish(nullish, current);
                self.asm.br_if_not(nullish, &skip);
                let target_ty = prepared.ty().clone();
                let (reg, ty) = self.expression(value)?;
                self.check_assign(&ty, &target_ty, value.span(), "??= value")?;
                let reg = self.coerce(reg, &ty, &target_ty)?;
                self.write_prepared(&mut prepared, reg)?;
            }
            _ => unreachable!(),
        }
        self.asm.jump(&end);
        self.asm.label(&skip);
        self.asm.jump(&end);
        self.asm.label(&end);
        self.temps = mark;
        Ok(())
    }

    fn update(
        &mut self,
        target: &Expr,
        op: UpdateOp,
        prefix: bool,
        span: Span,
    ) -> Result<(u8, Ty), Error> {
        let mark = self.temps;
        let mut prepared = self.prepare_target(target)?;
        let (old, old_ty) = self.read_prepared(&prepared)?;
        let old_saved = self.alloc_temp()?;
        self.asm.reg(Op::Mov, old_saved, old);
        let one = self.alloc_temp()?;
        match old_ty {
            Ty::Int => self.asm.const_i32(one, 1),
            Ty::Long => self.asm.const_i64(one, 1),
            Ty::Float => self.asm.const_f64(one, 1.0),
            other => {
                return Err(Error::new(span, format!("cannot update {}", other.name())));
            }
        }
        let dest = self.alloc_temp()?;
        let op = match op {
            UpdateOp::Increment => BinaryOp::Add,
            UpdateOp::Decrement => BinaryOp::Sub,
        };
        let result_ty = self.binary(op, &old_ty, &old_ty, dest, old_saved, one, span)?;
        self.write_prepared(&mut prepared, dest)?;
        let result = if prefix { dest } else { old_saved };
        self.temps = mark + 1;
        Ok((result, result_ty))
    }

    // ---- assignment targets ---------------------------------------------

    fn prepare_target(&mut self, target: &Expr) -> Result<PreparedTarget, Error> {
        match target {
            Expr::Var(name, span) => {
                if let Some(var) = self.lookup_optional(name) {
                    if !var.mutable {
                        return Err(Error::new(
                            *span,
                            format!("cannot assign to immutable binding `{name}`"),
                        ));
                    }
                    return Ok(PreparedTarget::Var(var));
                }
                let with_field = self.with_stack.iter().rev().find_map(|(with_name, ty)| {
                    self.types
                        .field(ty, name)
                        .map(|(index, field_ty)| (with_name.clone(), index, field_ty))
                });
                if let Some((with_name, index, field_ty)) = with_field {
                    let var = self.lookup_optional(&with_name).ok_or_else(|| {
                        Error::new(*span, format!("unknown variable '{with_name}'"))
                    })?;
                    let (object_reg, _) = self.read_var(&var)?;
                    return Ok(PreparedTarget::Member {
                        object: object_reg,
                        index: index as u16,
                        ty: field_ty,
                    });
                }
                Err(Error::new(*span, format!("unknown variable '{name}'")))
            }
            Expr::Member { object, name, span } => {
                let (object_reg, object_ty) = self.expression(object)?;
                let object_ty = self.resolve(&object_ty)?;
                if !self.allow_readonly
                    && let Ty::Class(class_name) = &object_ty
                    && let Some(class) = self.ctx.classes.get(class_name)
                    && class.readonly.contains(name)
                {
                    return Err(Error::new(
                        *span,
                        format!("cannot assign to readonly field '{name}'"),
                    ));
                }
                if !self.allow_readonly && self.types.field_readonly(&object_ty, name) {
                    return Err(Error::new(
                        *span,
                        format!("cannot assign to readonly field '{name}'"),
                    ));
                }
                let (index, field_ty) = self.field(&object_ty, name, *span)?;
                Ok(PreparedTarget::Member {
                    object: object_reg,
                    index: index as u16,
                    ty: field_ty,
                })
            }
            Expr::Index {
                object,
                index,
                span,
            } => {
                let (object_reg, object_ty) = self.expression(object)?;
                let object_ty = self.resolve(&object_ty)?;
                let (index_reg, index_ty) = self.expression(index)?;
                match &object_ty {
                    Ty::Array(element) => {
                        self.expect_type(&index_ty, &Ty::Int, *span, "array index")?;
                        Ok(PreparedTarget::Array {
                            object: object_reg,
                            index: index_reg,
                            ty: (**element).clone(),
                        })
                    }
                    Ty::Applied { name, args } if name == "Map" => Ok(PreparedTarget::Map {
                        object: object_reg,
                        key: index_reg,
                        ty: args.get(1).cloned().unwrap_or(Ty::Any),
                    }),
                    Ty::Class(class_name) => {
                        self.ensure_class(class_name)?;
                        let getter = self.operator_named(class_name, "__operator_index");
                        let setter = self.operator_named(class_name, "__operator_index_set");
                        if getter.is_none() && setter.is_none() {
                            return Err(Error::new(
                                *span,
                                format!("class '{}' does not overload `[]`", class_name),
                            ));
                        }
                        let index_ty_expected = getter
                            .as_ref()
                            .or(setter.as_ref())
                            .and_then(|method| method.params.first().cloned())
                            .unwrap_or(Ty::Any);
                        self.check_assign(&index_ty, &index_ty_expected, *span, "index")?;
                        let index_reg = self.coerce(index_reg, &index_ty, &index_ty_expected)?;
                        let ty = getter
                            .as_ref()
                            .map(|method| method.ret.clone())
                            .or_else(|| {
                                setter
                                    .as_ref()
                                    .and_then(|method| method.params.get(1).cloned())
                            })
                            .unwrap_or(Ty::Any);
                        Ok(PreparedTarget::ClassIndex {
                            object: object_reg,
                            index: index_reg,
                            ty,
                            getter,
                            setter,
                        })
                    }
                    other => Err(Error::new(*span, format!("cannot index {}", other.name()))),
                }
            }
            other => Err(Error::new(other.span(), "invalid assignment target")),
        }
    }

    fn read_prepared(&mut self, target: &PreparedTarget) -> Result<(u8, Ty), Error> {
        match target {
            PreparedTarget::Var(var) => self.read_var(var),
            PreparedTarget::Member { object, index, ty } => {
                let dest = self.alloc_temp()?;
                self.asm.struct_get(dest, *object, *index);
                Ok((dest, ty.clone()))
            }
            PreparedTarget::Array { object, index, ty } => {
                let dest = self.alloc_temp()?;
                self.asm.array_get(dest, *object, *index);
                Ok((dest, ty.clone()))
            }
            PreparedTarget::Map { object, key, ty } => {
                let dest = self.alloc_temp()?;
                self.asm.map_get(dest, *object, *key);
                Ok((dest, ty.clone()))
            }
            PreparedTarget::ClassIndex {
                object,
                index,
                ty,
                getter,
                ..
            } => {
                let getter = getter.clone().ok_or_else(|| {
                    Error::plain("this index target is not readable; define `operator []`")
                })?;
                let dest = self.alloc_temp()?;
                self.asm.reg(Op::Mov, 0, *object);
                self.asm.reg(Op::Mov, 1, *index);
                self.asm.call(getter.index, 2);
                self.asm.reg(Op::Mov, dest, 0);
                Ok((dest, ty.clone()))
            }
        }
    }

    fn write_prepared(&mut self, target: &mut PreparedTarget, value: u8) -> Result<(), Error> {
        match target {
            PreparedTarget::Var(var) => self.write_var(var, value),
            PreparedTarget::Member { object, index, .. } => {
                self.asm.struct_set(*object, value, *index);
                Ok(())
            }
            PreparedTarget::Array { object, index, .. } => {
                self.asm.array_set(*object, *index, value);
                Ok(())
            }
            PreparedTarget::Map { object, key, .. } => {
                self.asm.map_set(*object, *key, value);
                Ok(())
            }
            PreparedTarget::ClassIndex {
                object,
                index,
                setter,
                ..
            } => {
                let setter = setter.clone().ok_or_else(|| {
                    Error::plain("this index target is not writable; define `operator []=`")
                })?;
                if setter.params.len() != 2 {
                    return Err(Error::plain(
                        "an index assignment operator must take an index and a value",
                    ));
                }
                self.asm.reg(Op::Mov, 0, *object);
                self.asm.reg(Op::Mov, 1, *index);
                self.asm.reg(Op::Mov, 2, value);
                self.asm.call(setter.index, 3);
                Ok(())
            }
        }
    }

    // ---- operators -------------------------------------------------------

    fn logical(
        &mut self,
        op: BinaryOp,
        left: &Expr,
        right: &Expr,
        span: Span,
    ) -> Result<(u8, Ty), Error> {
        let mark = self.temps;
        let dest = self.alloc_temp()?;
        let shortcut = self.fresh_label("logic_short");
        let end = self.fresh_label("logic_end");
        let (left_reg, left_ty) = self.expression(left)?;
        self.expect_type(&left_ty, &Ty::Bool, span, "logical operand")?;
        match op {
            BinaryOp::And => {
                self.asm.br_if_not(left_reg, &shortcut);
                let (right_reg, right_ty) = self.expression(right)?;
                self.expect_type(&right_ty, &Ty::Bool, right.span(), "logical operand")?;
                self.asm.reg(Op::Mov, dest, right_reg);
                self.asm.jump(&end);
                self.asm.label(&shortcut);
                self.const_bool(dest, false)?;
                self.asm.label(&end);
            }
            BinaryOp::Or => {
                self.asm.br_if(left_reg, &shortcut);
                let (right_reg, right_ty) = self.expression(right)?;
                self.expect_type(&right_ty, &Ty::Bool, right.span(), "logical operand")?;
                self.asm.reg(Op::Mov, dest, right_reg);
                self.asm.jump(&end);
                self.asm.label(&shortcut);
                self.const_bool(dest, true)?;
                self.asm.label(&end);
            }
            _ => unreachable!(),
        }
        self.temps = mark + 1;
        Ok((dest, Ty::Bool))
    }

    #[allow(clippy::too_many_arguments)]
    fn binary(
        &mut self,
        op: BinaryOp,
        left: &Ty,
        right: &Ty,
        dest: u8,
        a: u8,
        b: u8,
        span: Span,
    ) -> Result<Ty, Error> {
        if let Ty::Class(class_name) = left {
            self.ensure_class(class_name)?;
            let (method, swap, negate) = match self.operator_method(class_name, op) {
                Some(method) => (Some(method), false, false),
                None => match op {
                    BinaryOp::Ne => (
                        self.operator_named(class_name, "__operator_eq"),
                        false,
                        true,
                    ),
                    BinaryOp::Gt => (
                        self.operator_named(class_name, "__operator_lt"),
                        true,
                        false,
                    ),
                    BinaryOp::Ge => (
                        self.operator_named(class_name, "__operator_lt"),
                        false,
                        true,
                    ),
                    BinaryOp::Le => (self.operator_named(class_name, "__operator_lt"), true, true),
                    _ => (None, false, false),
                },
            };
            if let Some(method) = method {
                if method.params.len() != 1 {
                    return Err(Error::new(
                        span,
                        format!(
                            "operator '{}' must take one parameter",
                            operator_method_name(op)
                        ),
                    ));
                }
                let (first, second) = if swap { (b, a) } else { (a, b) };
                self.asm.reg(Op::Mov, 0, first);
                self.asm.reg(Op::Mov, 1, second);
                self.asm.call(method.index, 2);
                self.asm.reg(Op::Mov, dest, 0);
                if negate {
                    self.bool_not(dest, dest)?;
                    return Ok(Ty::Bool);
                }
                return Ok(method.ret);
            }
        }
        if matches!(op, BinaryOp::Eq | BinaryOp::Ne) && (left.is_nullish() || right.is_nullish()) {
            return self.nullish_equality(op == BinaryOp::Eq, left, right, dest, a, b);
        }
        let string_add = op == BinaryOp::Add
            && matches!(left, Ty::String | Ty::StringLiteral(_) | Ty::Template(_))
            && matches!(right, Ty::String | Ty::StringLiteral(_) | Ty::Template(_));
        if left != right && !(matches!(op, BinaryOp::Eq | BinaryOp::Ne)) && !string_add {
            return Err(Error::new(
                span,
                format!(
                    "no implicit coercion: {} and {} are different types",
                    left.name(),
                    right.name()
                ),
            ));
        }
        let numeric = matches!(left, Ty::Int | Ty::Long | Ty::Float);
        match op {
            BinaryOp::Add
            | BinaryOp::Sub
            | BinaryOp::Mul
            | BinaryOp::Div
            | BinaryOp::Rem
            | BinaryOp::Pow => {
                if matches!(left, Ty::String | Ty::StringLiteral(_) | Ty::Template(_))
                    && op == BinaryOp::Add
                {
                    self.asm.reg3(Op::StringConcat, dest, a, b);
                    return Ok(Ty::String);
                }
                if !numeric {
                    return Err(Error::new(
                        span,
                        format!("operator is not defined for {}", left.name()),
                    ));
                }
                if op == BinaryOp::Rem && left == &Ty::Float {
                    return Err(Error::new(span, "float does not support `%`"));
                }
                let instruction = match (left, op) {
                    (Ty::Int, BinaryOp::Add) => Op::I32Add,
                    (Ty::Int, BinaryOp::Sub) => Op::I32Sub,
                    (Ty::Int, BinaryOp::Mul) => Op::I32Mul,
                    (Ty::Int, BinaryOp::Div) => Op::I32DivS,
                    (Ty::Int, BinaryOp::Rem) => Op::I32RemS,
                    (Ty::Int, BinaryOp::Pow) => Op::I32Pow,
                    (Ty::Long, BinaryOp::Add) => Op::I64Add,
                    (Ty::Long, BinaryOp::Sub) => Op::I64Sub,
                    (Ty::Long, BinaryOp::Mul) => Op::I64Mul,
                    (Ty::Long, BinaryOp::Div) => Op::I64DivS,
                    (Ty::Long, BinaryOp::Rem) => Op::I64RemS,
                    (Ty::Long, BinaryOp::Pow) => Op::I64Pow,
                    (Ty::Float, BinaryOp::Add) => Op::F64Add,
                    (Ty::Float, BinaryOp::Sub) => Op::F64Sub,
                    (Ty::Float, BinaryOp::Mul) => Op::F64Mul,
                    (Ty::Float, BinaryOp::Div) => Op::F64Div,
                    (Ty::Float, BinaryOp::Pow) => Op::F64Pow,
                    _ => unreachable!(),
                };
                self.asm.reg3(instruction, dest, a, b);
                Ok(left.clone())
            }
            BinaryOp::BitAnd
            | BinaryOp::BitOr
            | BinaryOp::BitXor
            | BinaryOp::Shl
            | BinaryOp::Shr
            | BinaryOp::ShrU => {
                let instruction = match (left, op) {
                    (Ty::Int, BinaryOp::BitAnd) => Op::I32And,
                    (Ty::Int, BinaryOp::BitOr) => Op::I32Or,
                    (Ty::Int, BinaryOp::BitXor) => Op::I32Xor,
                    (Ty::Int, BinaryOp::Shl) => Op::I32Shl,
                    (Ty::Int, BinaryOp::Shr) => Op::I32ShrS,
                    (Ty::Int, BinaryOp::ShrU) => Op::I32ShrU,
                    (Ty::Long, BinaryOp::BitAnd) => Op::I64And,
                    (Ty::Long, BinaryOp::BitOr) => Op::I64Or,
                    (Ty::Long, BinaryOp::BitXor) => Op::I64Xor,
                    (Ty::Long, BinaryOp::Shl) => Op::I64Shl,
                    (Ty::Long, BinaryOp::Shr) => Op::I64ShrS,
                    (Ty::Long, BinaryOp::ShrU) => Op::I64ShrU,
                    _ => {
                        return Err(Error::new(
                            span,
                            format!("bitwise operators need integers, not {}", left.name()),
                        ));
                    }
                };
                self.asm.reg3(instruction, dest, a, b);
                Ok(left.clone())
            }
            BinaryOp::Eq | BinaryOp::Ne => {
                let equal = op == BinaryOp::Eq;
                match left {
                    Ty::Int => {
                        self.asm
                            .reg3(if equal { Op::I32Eq } else { Op::I32Ne }, dest, a, b);
                    }
                    Ty::Long => {
                        self.asm
                            .reg3(if equal { Op::I64Eq } else { Op::I64Ne }, dest, a, b);
                    }
                    Ty::Float => {
                        self.asm
                            .reg3(if equal { Op::F64Eq } else { Op::F64Ne }, dest, a, b);
                    }
                    Ty::String | Ty::StringLiteral(_) | Ty::Template(_) => {
                        self.asm.reg3(Op::StringEq, dest, a, b);
                        if !equal {
                            let inverted = self.alloc_temp()?;
                            self.bool_not(inverted, dest)?;
                            self.asm.reg(Op::Mov, dest, inverted);
                        }
                    }
                    Ty::Union(parts)
                        if parts.iter().all(|part| {
                            matches!(part, Ty::String | Ty::StringLiteral(_) | Ty::Template(_))
                        }) =>
                    {
                        self.asm.reg3(Op::StringEq, dest, a, b);
                        if !equal {
                            let inverted = self.alloc_temp()?;
                            self.bool_not(inverted, dest)?;
                            self.asm.reg(Op::Mov, dest, inverted);
                        }
                    }
                    Ty::Bool => self.bool_equality(dest, a, b, equal)?,
                    Ty::Enum(name)
                        if self
                            .ctx
                            .enums
                            .get(name)
                            .map(|e| e.all_simple)
                            .unwrap_or(false) =>
                    {
                        self.asm
                            .reg3(if equal { Op::I32Eq } else { Op::I32Ne }, dest, a, b);
                    }
                    Ty::Any
                    | Ty::Object(_)
                    | Ty::Array(_)
                    | Ty::Tuple(_)
                    | Ty::Function { .. }
                    | Ty::Class(_)
                    | Ty::Enum(_)
                    | Ty::Applied { .. } => {
                        self.asm.reg3(Op::RefEq, dest, a, b);
                        if !equal {
                            let inverted = self.alloc_temp()?;
                            self.bool_not(inverted, dest)?;
                            self.asm.reg(Op::Mov, dest, inverted);
                        }
                    }
                    Ty::Unit | Ty::Undefined | Ty::Null => {
                        let literal = equal;
                        self.const_bool(dest, literal)?;
                    }
                    Ty::Named(_)
                    | Ty::Generic(_)
                    | Ty::KeyOf(_)
                    | Ty::Intersection(_)
                    | Ty::Union(_)
                    | Ty::Conditional { .. }
                    | Ty::Mapped { .. } => {
                        self.asm.reg3(Op::RefEq, dest, a, b);
                        if !equal {
                            let inverted = self.alloc_temp()?;
                            self.bool_not(inverted, dest)?;
                            self.asm.reg(Op::Mov, dest, inverted);
                        }
                    }
                }
                Ok(Ty::Bool)
            }
            BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                if !numeric {
                    return Err(Error::new(
                        span,
                        format!("ordering comparison is not defined for {}", left.name()),
                    ));
                }
                let instruction = match (left, op) {
                    (Ty::Int, BinaryOp::Lt) => Op::I32LtS,
                    (Ty::Int, BinaryOp::Le) => Op::I32LeS,
                    (Ty::Int, BinaryOp::Gt) => Op::I32GtS,
                    (Ty::Int, BinaryOp::Ge) => Op::I32GeS,
                    (Ty::Long, BinaryOp::Lt) => Op::I64LtS,
                    (Ty::Long, BinaryOp::Le) => Op::I64LeS,
                    (Ty::Long, BinaryOp::Gt) => Op::I64GtS,
                    (Ty::Long, BinaryOp::Ge) => Op::I64GeS,
                    (Ty::Float, BinaryOp::Lt) => Op::F64Lt,
                    (Ty::Float, BinaryOp::Le) => Op::F64Le,
                    (Ty::Float, BinaryOp::Gt) => Op::F64Gt,
                    (Ty::Float, BinaryOp::Ge) => Op::F64Ge,
                    _ => unreachable!(),
                };
                self.asm.reg3(instruction, dest, a, b);
                Ok(Ty::Bool)
            }
            BinaryOp::And | BinaryOp::Or | BinaryOp::Nullish => {
                unreachable!("logical operators use control flow")
            }
        }
    }

    fn nullish_equality(
        &mut self,
        equal: bool,
        left: &Ty,
        right: &Ty,
        dest: u8,
        a: u8,
        b: u8,
    ) -> Result<Ty, Error> {
        if left.is_nullish() && right.is_nullish() {
            self.const_bool(dest, equal)?;
            return Ok(Ty::Bool);
        }
        let value = if left.is_nullish() { b } else { a };
        let check = self.alloc_temp()?;
        self.asm.is_nullish(check, value);
        if !equal {
            let inverted = self.alloc_temp()?;
            self.bool_not(inverted, check)?;
            self.asm.reg(Op::Mov, dest, inverted);
        } else {
            self.asm.reg(Op::Mov, dest, check);
        }
        Ok(Ty::Bool)
    }

    // ---- helpers ---------------------------------------------------------

    fn compile_parameters(&mut self, params: &[Param]) -> Result<(), Error> {
        self.scopes.push(BTreeMap::new());
        let needs_arg_ops = params
            .iter()
            .any(|param| param.rest || param.default.is_some());
        if !needs_arg_ops {
            // Fast path: keep packages that do not use defaults/rest loadable on
            // the original VM (no ArgCount/ArgAt opcodes).
            for (index, param) in params.iter().enumerate() {
                let ty = self.resolve(&param.ty)?;
                let value = self.alloc_temp()?;
                self.asm
                    .reg(Op::Mov, value, (index + self.arg_offset as usize) as u8);
                self.bind_pattern(&param.pattern, &ty, value, false)?;
            }
            self.temps = 0;
            return Ok(());
        }

        let argc = self.alloc_temp()?;
        self.asm.arg_count(argc);
        for (user_index, param) in params.iter().enumerate() {
            if param.rest {
                let declared = self.resolve(&param.ty)?;
                let ty = match declared {
                    Ty::Array(_) => declared,
                    other => Ty::Array(Box::new(other)),
                };
                let array = self.build_rest(argc, user_index)?;
                self.bind_pattern(&param.pattern, &ty, array, false)?;
                break;
            }
            let ty = self.resolve(&param.ty)?;
            let value = self.param_value(argc, user_index, param, &ty)?;
            self.bind_pattern(&param.pattern, &ty, value, false)?;
        }
        self.temps = 0;
        Ok(())
    }

    fn param_value(&mut self, argc: u8, index: usize, param: &Param, ty: &Ty) -> Result<u8, Error> {
        let dest = self.alloc_temp()?;
        let has_value = self.alloc_temp()?;
        let index_reg = self.alloc_temp()?;
        self.asm
            .const_i32(index_reg, (index + self.arg_offset as usize) as i32);
        self.asm.reg3(Op::I32LtS, has_value, index_reg, argc);
        let default_label = self.fresh_label("param_default");
        let end_label = self.fresh_label("param_end");
        self.asm.br_if_not(has_value, &default_label);
        self.asm
            .reg(Op::Mov, dest, (index + self.arg_offset as usize) as u8);
        self.asm.jump(&end_label);
        self.asm.label(&default_label);
        if let Some(default) = &param.default {
            let (reg, actual) = self.expression(default)?;
            self.check_assign(&actual, ty, default.span(), "default value")?;
            let reg = self.coerce(reg, &actual, ty)?;
            self.asm.reg(Op::Mov, dest, reg);
        } else {
            self.asm.const_unit(dest);
        }
        self.asm.label(&end_label);
        Ok(dest)
    }

    fn build_rest(&mut self, argc: u8, fixed: usize) -> Result<u8, Error> {
        let mark = self.temps;
        let array = self.alloc_temp()?;
        let length = self.alloc_temp()?;
        let fixed_reg = self.alloc_temp()?;
        self.asm
            .const_i32(fixed_reg, (fixed + self.arg_offset as usize) as i32);
        self.asm.reg3(Op::I32Sub, length, argc, fixed_reg);
        let zero = self.alloc_temp()?;
        self.asm.const_i32(zero, 0);
        let negative = self.alloc_temp()?;
        self.asm.reg3(Op::I32LtS, negative, length, zero);
        self.asm.select(length, negative, zero, length);
        self.asm.array_new(array, length, 0);
        let index = self.alloc_temp()?;
        self.asm.const_i32(index, 0);
        let arg_index = self.alloc_temp()?;
        let item = self.alloc_temp()?;
        let start = self.fresh_label("rest_start");
        let end = self.fresh_label("rest_end");
        self.asm.label(&start);
        let condition = self.alloc_temp()?;
        self.asm.reg3(Op::I32LtS, condition, index, length);
        self.asm.br_if_not(condition, &end);
        self.asm.reg3(Op::I32Add, arg_index, index, fixed_reg);
        self.asm.arg_at(item, arg_index);
        self.asm.array_set(array, index, item);
        let one = self.alloc_temp()?;
        self.asm.const_i32(one, 1);
        self.asm.reg3(Op::I32Add, index, index, one);
        self.asm.jump(&start);
        self.asm.label(&end);
        self.temps = mark + 1;
        Ok(array)
    }

    fn compile_class_new(&mut self, info: &ClassInfo, _class: &ClassDecl) -> Result<(), Error> {
        self.allow_readonly = true;
        self.scopes.push(BTreeMap::new());
        let this_reg = self.alloc_temp()?;
        let type_index = self.ctx.struct_type(info.fields.len())?;
        self.asm.struct_new(this_reg, type_index);
        let this_local = self.alloc_local()?;
        self.asm.reg(Op::Mov, this_local, this_reg);
        self.define(
            "this",
            Var {
                reg: this_local,
                ty: Ty::Class(info.name.clone()),
                mutable: false,
                boxed: self.boxed.contains("this"),
            },
        )?;
        // Field defaults, including inherited fields.
        for (index, field) in info.fields.iter().enumerate() {
            if let Some(default) = info.defaults.get(&field.name) {
                let (reg, actual) = self.expression(default)?;
                self.check_assign(&actual, &field.ty, default.span(), "field default")?;
                let reg = self.coerce(reg, &actual, &field.ty)?;
                self.asm.struct_set(this_local, reg, index as u16);
            }
        }
        if let Some(constructor) = &info.constructor
            && let Some(body) = &constructor.body
        {
            self.compile_parameters(&constructor.params)?;
            let mut statements = body.statements.clone();
            let mut super_args = None;
            if let Some(Stmt::Expr(Expr::Call { callee, args, .. })) = statements.first()
                && matches!(callee.as_ref(), Expr::Var(name, _) if name == "super")
            {
                super_args = Some(args.clone());
                statements.remove(0);
            }
            if let Some(base) = &info.base {
                let base_info = self.ctx.classes[base].clone();
                self.compile_super(&base_info, super_args.as_deref().unwrap_or(&[]))?;
            } else if super_args.is_some() {
                return Err(Error::new(
                    constructor.span,
                    "`super(...)` requires a base class",
                ));
            }
            self.compile_block(&Block {
                statements,
                span: body.span,
            })?;
        } else if let Some(base) = &info.base {
            let base_info = self.ctx.classes[base].clone();
            self.compile_super(&base_info, &[])?;
        }
        self.asm.reg(Op::Mov, 0, this_local);
        self.asm.ret();
        Ok(())
    }

    fn compile_super(&mut self, base: &ClassInfo, args: &[CallArg]) -> Result<(), Error> {
        let saved = std::mem::replace(&mut self.env, base.env.clone());
        let result = self.compile_super_inner(base, args);
        self.env = saved;
        result
    }

    fn compile_super_inner(&mut self, base: &ClassInfo, args: &[CallArg]) -> Result<(), Error> {
        let Some(constructor) = &base.constructor else {
            if !args.is_empty() {
                return Err(Error::plain("the base class has no constructor to call"));
            }
            return Ok(());
        };
        let Some(body) = &constructor.body else {
            return Ok(());
        };
        self.scopes.push(BTreeMap::new());
        for (index, param) in constructor.params.iter().enumerate() {
            if param.rest {
                let declared = self.resolve(&param.ty)?;
                let (array_ty, element_ty) = match declared {
                    Ty::Array(element) => (Ty::Array(element.clone()), *element),
                    other => (Ty::Array(Box::new(other.clone())), other),
                };
                let base = self.temps;
                let array = self.alloc_temp()?;
                let length = self.alloc_temp()?;
                let rest_args = &args[index.min(args.len())..];
                self.asm.const_i32(length, rest_args.len() as i32);
                let item_mark = self.temps;
                self.asm.array_new(array, length, 0);
                for (offset, arg) in rest_args.iter().enumerate() {
                    let CallArg::Value(argument) = arg else {
                        return Err(Error::new(
                            value_span(arg),
                            "spread arguments are not supported in `super(...)`",
                        ));
                    };
                    let (reg, actual) = self.expression(argument)?;
                    self.check_assign(
                        &actual,
                        &element_ty,
                        argument.span(),
                        "super rest argument",
                    )?;
                    let reg = self.coerce(reg, &actual, &element_ty)?;
                    let index_reg = self.alloc_temp()?;
                    self.asm.const_i32(index_reg, offset as i32);
                    self.asm.array_set(array, index_reg, reg);
                    self.temps = item_mark;
                }
                self.temps = base + 1;
                self.bind_pattern(&param.pattern, &array_ty, array, false)?;
                break;
            }
            let ty = self.resolve(&param.ty)?;
            let value = if let Some(CallArg::Value(argument)) = args.get(index) {
                let (reg, actual) = self.expression(argument)?;
                self.check_assign(&actual, &ty, argument.span(), "super argument")?;
                self.coerce(reg, &actual, &ty)?
            } else if let Some(default) = &param.default {
                let (reg, actual) = self.expression(default)?;
                self.check_assign(&actual, &ty, default.span(), "super default")?;
                self.coerce(reg, &actual, &ty)?
            } else {
                return Err(Error::new(
                    constructor.span,
                    format!("missing super argument {}", index + 1),
                ));
            };
            self.bind_pattern(&param.pattern, &ty, value, false)?;
        }
        self.compile_block(body)?;
        self.scopes.pop();
        Ok(())
    }

    fn compile_method(
        &mut self,
        _info: &MethodInfo,
        method: &Function,
        class_name: &str,
    ) -> Result<(), Error> {
        self.scopes.push(BTreeMap::new());
        let this_reg = self.alloc_local()?;
        self.asm.reg(Op::Mov, this_reg, 0);
        self.define(
            "this",
            Var {
                reg: this_reg,
                ty: Ty::Class(class_name.to_string()),
                mutable: false,
                boxed: self.boxed.contains("this"),
            },
        )?;
        self.compile_parameters(&method.params)?;
        if let Some(body) = &method.body {
            self.compile_block(body)?;
        }
        self.emit_default_return(method.span)
    }

    fn compile_closure(&mut self, info: &ClosureInfo) -> Result<(), Error> {
        self.scopes.push(BTreeMap::new());
        let env_reg = self.alloc_local()?;
        self.asm.reg(Op::Mov, env_reg, 0);
        if info.dynamic_this {
            let this_reg = self.alloc_local()?;
            self.asm.reg(Op::Mov, this_reg, 1);
            let this_ty = match &info.this_ty {
                Some(ty) => self.resolve(ty)?,
                None => Ty::Any,
            };
            self.define(
                "this",
                Var {
                    reg: this_reg,
                    ty: this_ty,
                    mutable: false,
                    boxed: self.boxed.contains("this"),
                },
            )?;
        }
        for (index, name) in info.captures.iter().enumerate() {
            let ty = info.capture_types.get(name).cloned().unwrap_or(Ty::Any);
            let value = self.alloc_temp()?;
            let index_reg = self.alloc_temp()?;
            self.asm.const_i32(index_reg, index as i32);
            self.asm.array_get(value, env_reg, index_reg);
            let local = self.alloc_local()?;
            self.asm.reg(Op::Mov, local, value);
            self.define(
                name,
                Var {
                    reg: local,
                    ty,
                    mutable: true,
                    boxed: true,
                },
            )?;
            self.temps = 0;
        }
        self.arg_offset = if info.dynamic_this { 2 } else { 1 };
        self.with_stack = info.with_captures.clone();
        self.compile_parameters(&info.params)?;
        self.compile_block(&info.body)?;
        self.emit_default_return(Span::new(0, 0))
    }

    fn emit_default_return(&mut self, span: Span) -> Result<(), Error> {
        match &self.ret {
            Ty::Unit => self.asm.ret(),
            Ty::Int => {
                self.asm.const_i32(0, 0);
                self.asm.ret();
            }
            Ty::Long => {
                self.asm.const_i64(0, 0);
                self.asm.ret();
            }
            Ty::Float => {
                self.asm.const_f64(0, 0.0);
                self.asm.ret();
            }
            Ty::Bool => {
                self.const_bool(0, false)?;
                self.asm.ret();
            }
            Ty::String | Ty::StringLiteral(_) | Ty::Template(_) => {
                let value = self.string_literal("")?;
                self.asm.reg(Op::Mov, 0, value);
                self.asm.ret();
            }
            Ty::Any
            | Ty::Object(_)
            | Ty::Array(_)
            | Ty::Tuple(_)
            | Ty::Named(_)
            | Ty::KeyOf(_)
            | Ty::Class(_)
            | Ty::Enum(_)
            | Ty::Applied { .. }
            | Ty::Union(_)
            | Ty::Function { .. } => {
                let _ = span;
                self.asm.trap(0);
            }
            Ty::Null => {
                self.asm.const_null(0);
                self.asm.ret();
            }
            Ty::Undefined => {
                self.asm.const_unit(0);
                self.asm.ret();
            }
            Ty::Generic(_) | Ty::Intersection(_) | Ty::Conditional { .. } | Ty::Mapped { .. } => {
                self.asm.trap(0);
            }
        }
        Ok(())
    }

    fn const_bool(&mut self, dest: u8, value: bool) -> Result<(), Error> {
        let scratch = self.alloc_temp()?;
        self.asm.const_i32(scratch, if value { 0 } else { 1 });
        self.asm.reg(Op::I32Eqz, dest, scratch);
        self.temps -= 1;
        Ok(())
    }

    fn bool_not(&mut self, dest: u8, value: u8) -> Result<(), Error> {
        let truth = self.alloc_temp()?;
        self.const_bool(truth, true)?;
        let falsity = self.alloc_temp()?;
        self.const_bool(falsity, false)?;
        self.asm.select(dest, value, falsity, truth);
        Ok(())
    }

    fn bool_equality(&mut self, dest: u8, a: u8, b: u8, equal: bool) -> Result<(), Error> {
        let truth = self.alloc_temp()?;
        self.const_bool(truth, true)?;
        let falsity = self.alloc_temp()?;
        self.const_bool(falsity, false)?;
        let not_b = self.alloc_temp()?;
        self.asm.select(not_b, b, falsity, truth);
        if equal {
            self.asm.select(dest, a, b, not_b);
        } else {
            self.asm.select(dest, a, not_b, b);
        }
        Ok(())
    }

    fn string_literal(&mut self, value: &str) -> Result<u8, Error> {
        let mark = self.temps;
        let dest = self.alloc_temp()?;
        let (offset, length) = self.ctx.data.intern(value);
        let offset_reg = self.alloc_temp()?;
        self.asm.const_i32(
            offset_reg,
            i32::try_from(offset).map_err(|_| Error::plain("module string data exceeds 2 GiB"))?,
        );
        let length_reg = self.alloc_temp()?;
        self.asm.const_i32(
            length_reg,
            i32::try_from(length).map_err(|_| Error::plain("string literal exceeds 2 GiB"))?,
        );
        self.asm.string_new(dest, offset_reg, length_reg);
        self.temps = mark + 1;
        Ok(dest)
    }

    // ---- variables -------------------------------------------------------

    fn bind_pattern(
        &mut self,
        pattern: &Pattern,
        ty: &Ty,
        value: u8,
        mutable: bool,
    ) -> Result<(), Error> {
        match pattern {
            Pattern::Name(name, span) => self
                .define_value(name, ty.clone(), mutable, value)
                .map_err(|error| Error::at(span.line, span.column, error.message)),
            Pattern::Default {
                pattern: inner,
                value: default,
                ..
            } => {
                let mark = self.temps;
                let dest = self.alloc_temp()?;
                let nullish = self.alloc_temp()?;
                self.asm.is_nullish(nullish, value);
                let default_label = self.fresh_label("pattern_default");
                let end_label = self.fresh_label("pattern_default_end");
                self.asm.br_if(nullish, &default_label);
                self.asm.reg(Op::Mov, dest, value);
                self.asm.jump(&end_label);
                self.asm.label(&default_label);
                let (reg, actual) = self.expression(default)?;
                self.check_assign(&actual, ty, default.span(), "destructuring default")?;
                let reg = self.coerce(reg, &actual, ty)?;
                self.asm.reg(Op::Mov, dest, reg);
                self.asm.label(&end_label);
                let bind_ty = if *ty == Ty::Any {
                    actual
                } else {
                    non_nullish(ty).unwrap_or_else(|| ty.clone())
                };
                let result = self.bind_pattern(inner, &bind_ty, dest, mutable);
                self.temps = mark;
                result
            }
            Pattern::Object { fields, rest, span } => {
                let object_ty = self.resolve(ty)?;
                let Ty::Object(object_fields) = &object_ty else {
                    return Err(Error::new(
                        *span,
                        format!("cannot destructure {}", object_ty.name()),
                    ));
                };
                for (name, pattern, field_span) in fields {
                    let Some((index, field_ty)) = self.types.field(&object_ty, name) else {
                        if let Pattern::Default {
                            pattern: inner,
                            value: default,
                            ..
                        } = pattern
                        {
                            let (reg, actual) = self.expression(default)?;
                            self.bind_pattern(inner, &actual, reg, mutable)?;
                            continue;
                        }
                        return Err(Error::new(
                            *field_span,
                            format!("type {} has no field '{name}'", object_ty.name()),
                        ));
                    };
                    let field = self.alloc_temp()?;
                    self.asm.struct_get(field, value, index as u16);
                    self.bind_pattern(pattern, &field_ty, field, mutable)?;
                }
                if let Some(rest) = rest {
                    let rest_fields: Vec<Field> = object_fields
                        .iter()
                        .filter(|field| !fields.iter().any(|(name, _, _)| name == &field.name))
                        .cloned()
                        .collect();
                    let rest_ty = Ty::Object(rest_fields.clone());
                    let type_index = self.ctx.struct_type(rest_fields.len())?;
                    let rest_value = self.alloc_temp()?;
                    self.asm.struct_new(rest_value, type_index);
                    for (index, field) in rest_fields.iter().enumerate() {
                        let source = object_fields
                            .iter()
                            .position(|candidate| candidate.name == field.name)
                            .expect("rest field");
                        let item = self.alloc_temp()?;
                        self.asm.struct_get(item, value, source as u16);
                        self.asm.struct_set(rest_value, item, index as u16);
                    }
                    self.bind_pattern(rest, &rest_ty, rest_value, mutable)?;
                }
                Ok(())
            }
            Pattern::Array {
                elements,
                rest,
                span,
            } => {
                let array_ty = self.resolve(ty)?;
                let tuple_elements = match &array_ty {
                    Ty::Tuple(elements) => Some(elements.clone()),
                    _ => None,
                };
                let element_ty = match &array_ty {
                    Ty::Array(element) => (**element).clone(),
                    Ty::Tuple(elements) => elements.first().cloned().unwrap_or(Ty::Any),
                    Ty::Any => Ty::Any,
                    other => {
                        return Err(Error::new(
                            *span,
                            format!("cannot destructure {}", other.name()),
                        ));
                    }
                };
                let length = self.alloc_temp()?;
                self.asm.array_len(length, value);
                for (index, pattern) in elements.iter().enumerate() {
                    let bind_ty = match &tuple_elements {
                        Some(elements) => elements.get(index).cloned().unwrap_or(Ty::Any),
                        None => element_ty.clone(),
                    };
                    let index_reg = self.alloc_temp()?;
                    self.asm.const_i32(index_reg, index as i32);
                    let has = self.alloc_temp()?;
                    self.asm.reg3(Op::I32LtS, has, index_reg, length);
                    let element = self.alloc_temp()?;
                    let missing = self.fresh_label("pattern_missing");
                    let end = self.fresh_label("pattern_element");
                    self.asm.br_if_not(has, &missing);
                    self.asm.array_get(element, value, index_reg);
                    self.asm.jump(&end);
                    self.asm.label(&missing);
                    self.asm.const_unit(element);
                    self.asm.label(&end);
                    self.bind_pattern(pattern, &bind_ty, element, mutable)?;
                }
                if let Some(rest) = rest {
                    let length = self.alloc_temp()?;
                    self.asm.array_len(length, value);
                    let start = self.alloc_temp()?;
                    self.asm.const_i32(start, elements.len() as i32);
                    let rest_len = self.alloc_temp()?;
                    self.asm.reg3(Op::I32Sub, rest_len, length, start);
                    let rest_value = self.alloc_temp()?;
                    self.asm.array_new(rest_value, rest_len, 0);
                    let write_index = self.alloc_temp()?;
                    self.asm.const_i32(write_index, 0);
                    let loop_start = self.fresh_label("destructure_rest");
                    let loop_end = self.fresh_label("destructure_rest_end");
                    self.asm.label(&loop_start);
                    let condition = self.alloc_temp()?;
                    self.asm.reg3(Op::I32LtS, condition, write_index, rest_len);
                    self.asm.br_if_not(condition, &loop_end);
                    let read_index = self.alloc_temp()?;
                    self.asm.reg3(Op::I32Add, read_index, write_index, start);
                    let item = self.alloc_temp()?;
                    self.asm.array_get(item, value, read_index);
                    self.asm.array_set(rest_value, write_index, item);
                    let one = self.alloc_temp()?;
                    self.asm.const_i32(one, 1);
                    self.asm.reg3(Op::I32Add, write_index, write_index, one);
                    self.asm.jump(&loop_start);
                    self.asm.label(&loop_end);
                    self.bind_pattern(rest, &Ty::Array(Box::new(element_ty)), rest_value, mutable)?;
                }
                Ok(())
            }
        }
    }

    fn define_value(&mut self, name: &str, ty: Ty, mutable: bool, value: u8) -> Result<(), Error> {
        let boxed = self.boxed.contains(name);
        if boxed {
            let type_index = self.ctx.struct_type(1)?;
            let box_reg = self.alloc_local()?;
            self.asm.struct_new(box_reg, type_index);
            self.asm.struct_set(box_reg, value, 0);
            self.define(
                name,
                Var {
                    reg: box_reg,
                    ty,
                    mutable,
                    boxed: true,
                },
            )
        } else {
            let reg = self.alloc_local()?;
            self.asm.reg(Op::Mov, reg, value);
            self.define(
                name,
                Var {
                    reg,
                    ty,
                    mutable,
                    boxed: false,
                },
            )
        }
    }

    fn read_var(&mut self, var: &Var) -> Result<(u8, Ty), Error> {
        let dest = self.alloc_temp()?;
        if var.boxed {
            self.asm.struct_get(dest, var.reg, 0);
        } else {
            self.asm.reg(Op::Mov, dest, var.reg);
        }
        Ok((dest, var.ty.clone()))
    }

    fn write_var(&mut self, var: &mut Var, value: u8) -> Result<(), Error> {
        if var.boxed {
            self.asm.struct_set(var.reg, value, 0);
        } else {
            self.asm.reg(Op::Mov, var.reg, value);
        }
        Ok(())
    }

    fn define(&mut self, name: &str, var: Var) -> Result<(), Error> {
        if self.scopes.last().expect("scope exists").contains_key(name) {
            return Err(Error::plain(format!(
                "'{name}' is already defined in this scope"
            )));
        }
        self.scopes
            .last_mut()
            .expect("scope exists")
            .insert(name.to_string(), var);
        Ok(())
    }

    fn lookup_optional(&self, name: &str) -> Option<Var> {
        for scope in self.scopes.iter().rev() {
            if let Some(var) = scope.get(name) {
                return Some(var.clone());
            }
        }
        None
    }

    fn ensure_class(&mut self, name: &str) -> Result<(), Error> {
        if self.ctx.classes.contains_key(name) {
            return Ok(());
        }
        let Some((base, args)) = self.types.class_specialization(name) else {
            return Ok(());
        };
        let Some(mut class) = self.ctx.class_decls.get(&base).cloned() else {
            return Ok(());
        };
        let mut next = self.ctx.next_closure_id;
        if let Some(constructor) = &mut class.constructor {
            renumber_closures(constructor, &mut next);
        }
        for method in &mut class.methods {
            renumber_closures(method, &mut next);
        }
        self.ctx.next_closure_id = next;
        let mut env = BTreeMap::new();
        for (param, arg) in class.type_params.iter().zip(&args) {
            env.insert(param.clone(), arg.clone());
        }
        build_class(self.ctx, &class, self.types, name, &env, true)?;
        Ok(())
    }

    fn operator_method(&self, class_name: &str, op: BinaryOp) -> Option<MethodInfo> {
        let name = operator_method_name(op);
        self.operator_named(class_name, name)
    }

    fn operator_named(&self, class_name: &str, name: &str) -> Option<MethodInfo> {
        self.ctx
            .classes
            .get(class_name)
            .and_then(|class| class.methods.get(name))
            .cloned()
    }

    fn field(&self, ty: &Ty, name: &str, span: Span) -> Result<(usize, Ty), Error> {
        self.types
            .field(ty, name)
            .ok_or_else(|| Error::new(span, format!("type {} has no field '{name}'", ty.name())))
    }

    fn expect_type(&self, actual: &Ty, expected: &Ty, span: Span, what: &str) -> Result<(), Error> {
        if actual == expected {
            Ok(())
        } else {
            Err(Error::new(
                span,
                format!(
                    "{what} must be {}, but it is {}",
                    expected.name(),
                    actual.name()
                ),
            ))
        }
    }

    fn check_assign(&self, from: &Ty, to: &Ty, span: Span, what: &str) -> Result<(), Error> {
        self.types
            .assignable(from, to)
            .map_err(|reason| Error::new(span, format!("{what}: {reason}")))
    }

    fn coerce(&mut self, reg: u8, from: &Ty, to: &Ty) -> Result<u8, Error> {
        let from = self.resolve(from)?;
        let to = self.resolve(to)?;
        if from == to || matches!(to, Ty::Any) || matches!(from, Ty::Any) {
            return Ok(reg);
        }
        if to.is_nullish() || from.is_nullish() {
            return Ok(reg);
        }
        match (&from, &to) {
            (Ty::Object(from_fields), Ty::Object(to_fields)) => {
                self.coerce_object(reg, from_fields, to_fields)
            }
            (Ty::Class(class_name), Ty::Object(to_fields)) => {
                let from_fields = self
                    .ctx
                    .classes
                    .get(class_name)
                    .ok_or_else(|| Error::plain(format!("unknown class '{class_name}'")))?
                    .fields
                    .clone();
                self.coerce_object(reg, &from_fields, to_fields)
            }
            (Ty::StringLiteral(_), Ty::String)
            | (Ty::String, Ty::StringLiteral(_))
            | (Ty::Template(_), Ty::String)
            | (Ty::StringLiteral(_), Ty::Template(_)) => Ok(reg),
            (Ty::Union(parts), Ty::String)
                if parts.iter().all(|part| {
                    matches!(part, Ty::String | Ty::StringLiteral(_) | Ty::Template(_))
                }) =>
            {
                Ok(reg)
            }
            (Ty::Array(_), Ty::Array(_)) => Ok(reg),
            (Ty::Tuple(_), Ty::Tuple(_)) | (Ty::Tuple(_), Ty::Array(_)) => Ok(reg),
            (Ty::Class(_), Ty::Class(_)) | (Ty::Enum(_), Ty::Enum(_)) => Ok(reg),
            (Ty::Function { .. }, Ty::Function { .. }) => Ok(reg),
            (Ty::Applied { .. }, Ty::Applied { .. }) => Ok(reg),
            (_, Ty::Union(parts)) => {
                if let Some(first) = parts
                    .iter()
                    .find(|part| matches!(part, Ty::Object(_) | Ty::Class(_)))
                {
                    self.coerce(reg, &from, first)
                } else {
                    Ok(reg)
                }
            }
            (Ty::Union(_), _) => Ok(reg),
            _ => Err(Error::plain(format!(
                "cannot coerce {} to {}",
                from.name(),
                to.name()
            ))),
        }
    }

    fn coerce_object(
        &mut self,
        reg: u8,
        from_fields: &[Field],
        to_fields: &[Field],
    ) -> Result<u8, Error> {
        if shape_equal(from_fields, to_fields) {
            return Ok(reg);
        }
        let mark = self.temps;
        let type_index = self.ctx.struct_type(to_fields.len())?;
        let dest = self.alloc_temp()?;
        self.asm.struct_new(dest, type_index);
        for (index, field) in to_fields.iter().enumerate() {
            let source = from_fields
                .iter()
                .position(|candidate| candidate.name == field.name);
            let value = self.alloc_temp()?;
            let value = if let Some(source) = source {
                let source_ty = from_fields[source].ty.clone();
                let target_ty = field.ty.clone();
                self.asm.struct_get(value, reg, source as u16);
                self.coerce(value, &source_ty, &target_ty)?
            } else if field.optional {
                self.asm.const_unit(value);
                value
            } else {
                return Err(Error::plain(format!(
                    "cannot reshape object: missing field '{}'",
                    field.name
                )));
            };
            self.asm.struct_set(dest, value, index as u16);
            self.temps = mark + 1;
        }
        Ok(dest)
    }

    fn alloc_local(&mut self) -> Result<u8, Error> {
        if self.next_local >= LOCAL_END {
            return Err(Error::plain(
                "too many local variables in one function; split the function or reduce nesting",
            ));
        }
        let reg = self.next_local;
        self.next_local += 1;
        Ok(reg)
    }

    fn alloc_temp(&mut self) -> Result<u8, Error> {
        if self.temps >= TEMP_COUNT {
            return Err(Error::plain(
                "expression is too complex; split it into smaller steps",
            ));
        }
        let reg = TEMP_BASE + self.temps;
        self.temps += 1;
        Ok(reg)
    }

    fn fresh_label(&mut self, prefix: &str) -> String {
        self.next_label += 1;
        format!("{prefix}_{}", self.next_label)
    }

    fn register_label(&mut self, break_target: String, continue_target: Option<String>) -> usize {
        let mark = self.labels.len();
        if let Some(label) = self.pending_label.take() {
            self.labels.push((label, break_target, continue_target));
        }
        mark
    }

    fn infer_expr_type(&self, expression: &Expr) -> Option<Ty> {
        match expression {
            Expr::Var(name, _) => self.lookup_optional(name).map(|var| var.ty),
            Expr::Int(..) => Some(Ty::Int),
            Expr::Long(..) => Some(Ty::Long),
            Expr::Float(..) => Some(Ty::Float),
            Expr::Bool(..) => Some(Ty::Bool),
            Expr::Str(..) => Some(Ty::String),
            Expr::Null(..) => Some(Ty::Null),
            Expr::Undefined(..) => Some(Ty::Undefined),
            Expr::Array(entries, _) => {
                let mut element = None;
                for entry in entries {
                    let ArrayEntry::Value(value) = entry else {
                        return Some(Ty::Array(Box::new(Ty::Any)));
                    };
                    let ty = self.infer_expr_type(value)?;
                    element = match element {
                        None => Some(ty),
                        Some(existing) if existing == ty => Some(existing),
                        Some(_) => Some(Ty::Any),
                    };
                }
                Some(Ty::Array(Box::new(element.unwrap_or(Ty::Any))))
            }
            Expr::Object(entries, _) => {
                let mut fields = Vec::new();
                for entry in entries {
                    match entry {
                        ObjectEntry::Field { name, value, span } => fields.push(Field {
                            name: name.clone(),
                            ty: self.infer_expr_type(value).unwrap_or(Ty::Any),
                            optional: false,
                            readonly: false,
                            span: *span,
                        }),
                        ObjectEntry::Spread { .. } => return None,
                    }
                }
                fields.sort_by(|a, b| a.name.cmp(&b.name));
                Some(Ty::Object(fields))
            }
            Expr::NonNull { value, .. } => self.infer_expr_type(value),
            Expr::Member { object, name, .. } | Expr::OptionalMember { object, name, .. } => {
                let object_ty = self.infer_expr_type(object)?;
                let object_ty = self.types.resolve(&object_ty).ok()?;
                self.types.field(&object_ty, name).map(|(_, ty)| ty)
            }
            Expr::Index { object, .. } => {
                let object_ty = self.infer_expr_type(object)?;
                let object_ty = self.types.resolve(&object_ty).ok()?;
                match object_ty {
                    Ty::Array(element) => Some(*element),
                    Ty::Applied { name, args } if name == "Map" => {
                        Some(args.get(1).cloned().unwrap_or(Ty::Any))
                    }
                    _ => None,
                }
            }
            Expr::New {
                callee, type_args, ..
            } => {
                let Expr::Var(name, _) = callee.as_ref() else {
                    return None;
                };
                let class = self.ctx.class_decls.get(name)?;
                if class.type_params.is_empty() {
                    return Some(Ty::Class(name.clone()));
                }
                if type_args.is_empty() {
                    return None;
                }
                let args = type_args
                    .iter()
                    .map(|ty| self.resolve(ty))
                    .collect::<Result<Vec<_>, _>>()
                    .ok()?;
                self.types.specialize_class(name, &args).ok()
            }
            Expr::Call { callee, .. } => {
                let callee_ty = self.infer_expr_type(callee)?;
                let callee_ty = non_nullish(&callee_ty).unwrap_or(callee_ty);
                match callee_ty {
                    Ty::Function { ret, .. } => Some(*ret),
                    Ty::Any => Some(Ty::Any),
                    _ => None,
                }
            }
            Expr::Closure {
                params,
                ret,
                dynamic_this,
                ..
            } => {
                let params = params
                    .iter()
                    .map(|param| self.resolve(&param.ty).unwrap_or(Ty::Any))
                    .collect();
                let ret = if *ret == Ty::Any {
                    Ty::Any
                } else {
                    self.resolve(ret).unwrap_or(Ty::Any)
                };
                Some(Ty::Function {
                    params,
                    ret: Box::new(ret),
                    dynamic_this: *dynamic_this,
                })
            }
            _ => None,
        }
    }
}

#[derive(Clone)]
enum ObjectPart {
    Field(String, Expr, Span),
    Spread(Expr),
}

fn flatten_object_parts(entries: &[ObjectEntry], out: &mut Vec<ObjectPart>) -> Result<(), Error> {
    for entry in entries {
        match entry {
            ObjectEntry::Field { name, value, span } => {
                out.push(ObjectPart::Field(name.clone(), value.clone(), *span))
            }
            ObjectEntry::Spread { value, span } => match value {
                Expr::Object(inner, _) => flatten_object_parts(inner, out)?,
                _ => {
                    let _ = span;
                    out.push(ObjectPart::Spread(value.clone()));
                }
            },
        }
    }
    Ok(())
}

fn non_nullish(ty: &Ty) -> Option<Ty> {
    match ty {
        Ty::Null | Ty::Undefined => None,
        Ty::Union(parts) => {
            let non: Vec<Ty> = parts.iter().filter_map(non_nullish).collect();
            match non.len() {
                0 => None,
                1 => non.into_iter().next(),
                _ => Some(Ty::Union(non)),
            }
        }
        other => Some(other.clone()),
    }
}

fn nullish_result(left: &Ty, right: &Ty) -> Ty {
    match non_nullish(left) {
        None => right.clone(),
        Some(left) => {
            if &left == right {
                left
            } else {
                Ty::Union(vec![left, right.clone()])
            }
        }
    }
}

fn shape_equal(left: &[Field], right: &[Field]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(a, b)| a.name == b.name && a.ty == b.ty)
}

fn value_span(arg: &CallArg) -> Span {
    match arg {
        CallArg::Value(value) | CallArg::Spread(value, _) => value.span(),
    }
}

fn specialization_key(name: &str, args: &[Ty]) -> String {
    let inner = args.iter().map(Ty::name).collect::<Vec<_>>().join(",");
    format!("{name}<{inner}>")
}

fn unify_type(
    pattern: &Ty,
    actual: &Ty,
    params: &BTreeSet<String>,
    bounds: &mut BTreeMap<String, Ty>,
) {
    match pattern {
        Ty::Generic(name) => {
            bounds.entry(name.clone()).or_insert_with(|| actual.clone());
        }
        Ty::Named(name) if params.contains(name) => {
            bounds.entry(name.clone()).or_insert_with(|| actual.clone());
        }
        Ty::Array(element) => {
            if let Ty::Array(actual) = actual {
                unify_type(element, actual, params, bounds);
            }
        }
        Ty::Applied { name, args } => {
            if let Ty::Applied {
                name: actual_name,
                args: actual_args,
            } = actual
                && name == actual_name
                && args.len() == actual_args.len()
            {
                for (pattern, actual) in args.iter().zip(actual_args) {
                    unify_type(pattern, actual, params, bounds);
                }
            }
        }
        Ty::Object(fields) => {
            if let Ty::Object(actual_fields) = actual {
                for field in fields {
                    if let Some(actual_field) = actual_fields
                        .iter()
                        .find(|actual| actual.name == field.name)
                    {
                        unify_type(&field.ty, &actual_field.ty, params, bounds);
                    }
                }
            }
        }
        Ty::Function {
            params: fn_params,
            ret,
            ..
        } => {
            if let Ty::Function {
                params: actual_params,
                ret: actual_ret,
                ..
            } = actual
                && fn_params.len() == actual_params.len()
            {
                for (pattern, actual) in fn_params.iter().zip(actual_params) {
                    unify_type(pattern, actual, params, bounds);
                }
                unify_type(ret, actual_ret, params, bounds);
            }
        }
        _ => {}
    }
}

fn closure_parents(closures: &BTreeMap<usize, ClosureInfo>) -> BTreeMap<usize, usize> {
    let mut parents = BTreeMap::new();
    for (id, info) in closures {
        let mut children = BTreeSet::new();
        collect_closure_ids_block(&info.body, &mut children);
        for child in children {
            parents.entry(child).or_insert(*id);
        }
    }
    parents
}

fn collect_closure_ids_block(block: &Block, out: &mut BTreeSet<usize>) {
    for statement in &block.statements {
        collect_closure_ids_stmt(statement, out);
    }
}

fn collect_closure_ids_stmt(statement: &Stmt, out: &mut BTreeSet<usize>) {
    match statement {
        Stmt::Let { pattern, value, .. } => {
            collect_closure_ids_pattern(pattern, out);
            collect_closure_ids_expr(value, out);
        }
        Stmt::Assign { target, value, .. } | Stmt::CompoundAssign { target, value, .. } => {
            collect_closure_ids_expr(target, out);
            collect_closure_ids_expr(value, out);
        }
        Stmt::Expr(expression) => collect_closure_ids_expr(expression, out),
        Stmt::If {
            condition,
            then_block,
            else_block,
            ..
        } => {
            collect_closure_ids_expr(condition, out);
            collect_closure_ids_block(then_block, out);
            if let Some(else_block) = else_block {
                collect_closure_ids_block(else_block, out);
            }
        }
        Stmt::While {
            condition, body, ..
        } => {
            collect_closure_ids_expr(condition, out);
            collect_closure_ids_block(body, out);
        }
        Stmt::DoWhile {
            body, condition, ..
        } => {
            collect_closure_ids_block(body, out);
            collect_closure_ids_expr(condition, out);
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
            ..
        } => {
            if let Some(init) = init {
                collect_closure_ids_stmt(init, out);
            }
            if let Some(condition) = condition {
                collect_closure_ids_expr(condition, out);
            }
            if let Some(update) = update {
                collect_closure_ids_stmt(update, out);
            }
            collect_closure_ids_block(body, out);
        }
        Stmt::ForOf {
            pattern,
            iterable,
            body,
            ..
        } => {
            collect_closure_ids_pattern(pattern, out);
            collect_closure_ids_expr(iterable, out);
            collect_closure_ids_block(body, out);
        }
        Stmt::ForIn {
            pattern,
            object,
            body,
            ..
        } => {
            collect_closure_ids_pattern(pattern, out);
            collect_closure_ids_expr(object, out);
            collect_closure_ids_block(body, out);
        }
        Stmt::Labeled { statement, .. } => collect_closure_ids_stmt(statement, out),
        Stmt::Switch {
            value,
            cases,
            default,
            ..
        } => {
            collect_closure_ids_expr(value, out);
            for case in cases {
                collect_closure_ids_expr(&case.value, out);
                collect_closure_ids_block(&case.body, out);
            }
            if let Some(default) = default {
                collect_closure_ids_block(default, out);
            }
        }
        Stmt::Return { value, .. } => {
            if let Some(value) = value {
                collect_closure_ids_expr(value, out);
            }
        }
        Stmt::Break { .. } | Stmt::Continue { .. } => {}
        Stmt::Throw { value, .. } => collect_closure_ids_expr(value, out),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            collect_closure_ids_block(body, out);
            if let Some(catch) = catch {
                collect_closure_ids_pattern(&catch.pattern, out);
                collect_closure_ids_block(&catch.body, out);
            }
            if let Some(finally) = finally {
                collect_closure_ids_block(finally, out);
            }
        }
        Stmt::With { object, body, .. } => {
            collect_closure_ids_expr(object, out);
            collect_closure_ids_block(body, out);
        }
    }
}

fn collect_closure_ids_pattern(pattern: &Pattern, out: &mut BTreeSet<usize>) {
    match pattern {
        Pattern::Name(..) => {}
        Pattern::Default { pattern, value, .. } => {
            collect_closure_ids_pattern(pattern, out);
            collect_closure_ids_expr(value, out);
        }
        Pattern::Object { fields, rest, .. } => {
            for (_, pattern, _) in fields {
                collect_closure_ids_pattern(pattern, out);
            }
            if let Some(rest) = rest {
                collect_closure_ids_pattern(rest, out);
            }
        }
        Pattern::Array { elements, rest, .. } => {
            for pattern in elements {
                collect_closure_ids_pattern(pattern, out);
            }
            if let Some(rest) = rest {
                collect_closure_ids_pattern(rest, out);
            }
        }
    }
}

fn collect_closure_ids_expr(expression: &Expr, out: &mut BTreeSet<usize>) {
    match expression {
        Expr::Int(..)
        | Expr::Long(..)
        | Expr::Float(..)
        | Expr::Bool(..)
        | Expr::Str(..)
        | Expr::Null(..)
        | Expr::Undefined(..)
        | Expr::Var(..)
        | Expr::JsxTag { .. } => {}
        Expr::Template(parts, _) => {
            for part in parts {
                if let TemplatePart::Expr(expression) = part {
                    collect_closure_ids_expr(expression, out);
                }
            }
        }
        Expr::Array(entries, _) => {
            for entry in entries {
                match entry {
                    ArrayEntry::Value(value) | ArrayEntry::Spread(value, _) => {
                        collect_closure_ids_expr(value, out)
                    }
                }
            }
        }
        Expr::Object(entries, _) => {
            for entry in entries {
                match entry {
                    ObjectEntry::Field { value, .. } | ObjectEntry::Spread { value, .. } => {
                        collect_closure_ids_expr(value, out)
                    }
                }
            }
        }
        Expr::Member { object, .. }
        | Expr::OptionalMember { object, .. }
        | Expr::Await { value: object, .. }
        | Expr::NonNull { value: object, .. }
        | Expr::Delete { target: object, .. }
        | Expr::Unary { value: object, .. }
        | Expr::Update { target: object, .. } => collect_closure_ids_expr(object, out),
        Expr::Index { object, index, .. } | Expr::OptionalIndex { object, index, .. } => {
            collect_closure_ids_expr(object, out);
            collect_closure_ids_expr(index, out);
        }
        Expr::Call { callee, args, .. } | Expr::New { callee, args, .. } => {
            collect_closure_ids_expr(callee, out);
            for arg in args {
                match arg {
                    CallArg::Value(value) | CallArg::Spread(value, _) => {
                        collect_closure_ids_expr(value, out)
                    }
                }
            }
        }
        Expr::Ternary {
            condition,
            then_value,
            else_value,
            ..
        } => {
            collect_closure_ids_expr(condition, out);
            collect_closure_ids_expr(then_value, out);
            collect_closure_ids_expr(else_value, out);
        }
        Expr::Closure { id, body, .. } => {
            out.insert(*id);
            collect_closure_ids_block(body, out);
        }
        Expr::Binary { left, right, .. } => {
            collect_closure_ids_expr(left, out);
            collect_closure_ids_expr(right, out);
        }
    }
}

fn renumber_closures(function: &mut Function, next: &mut usize) {
    for param in &mut function.params {
        renumber_pattern(&mut param.pattern, next);
        if let Some(default) = &mut param.default {
            renumber_expr(default, next);
        }
    }
    if let Some(body) = &mut function.body {
        renumber_block(body, next);
    }
}

fn renumber_pattern(pattern: &mut Pattern, next: &mut usize) {
    match pattern {
        Pattern::Name(..) => {}
        Pattern::Default { pattern, value, .. } => {
            renumber_pattern(pattern, next);
            renumber_expr(value, next);
        }
        Pattern::Object { fields, rest, .. } => {
            for (_, pattern, _) in fields {
                renumber_pattern(pattern, next);
            }
            if let Some(rest) = rest {
                renumber_pattern(rest, next);
            }
        }
        Pattern::Array { elements, rest, .. } => {
            for pattern in elements {
                renumber_pattern(pattern, next);
            }
            if let Some(rest) = rest {
                renumber_pattern(rest, next);
            }
        }
    }
}

fn renumber_block(block: &mut Block, next: &mut usize) {
    for statement in &mut block.statements {
        renumber_stmt(statement, next);
    }
}

fn renumber_stmt(statement: &mut Stmt, next: &mut usize) {
    match statement {
        Stmt::Let { pattern, value, .. } => {
            renumber_pattern(pattern, next);
            renumber_expr(value, next);
        }
        Stmt::Assign { target, value, .. } | Stmt::CompoundAssign { target, value, .. } => {
            renumber_expr(target, next);
            renumber_expr(value, next);
        }
        Stmt::Expr(expression) => renumber_expr(expression, next),
        Stmt::If {
            condition,
            then_block,
            else_block,
            ..
        } => {
            renumber_expr(condition, next);
            renumber_block(then_block, next);
            if let Some(else_block) = else_block {
                renumber_block(else_block, next);
            }
        }
        Stmt::While {
            condition, body, ..
        } => {
            renumber_expr(condition, next);
            renumber_block(body, next);
        }
        Stmt::DoWhile {
            body, condition, ..
        } => {
            renumber_block(body, next);
            renumber_expr(condition, next);
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
            ..
        } => {
            if let Some(init) = init {
                renumber_stmt(init, next);
            }
            if let Some(condition) = condition {
                renumber_expr(condition, next);
            }
            if let Some(update) = update {
                renumber_stmt(update, next);
            }
            renumber_block(body, next);
        }
        Stmt::ForOf {
            pattern,
            iterable,
            body,
            ..
        } => {
            renumber_pattern(pattern, next);
            renumber_expr(iterable, next);
            renumber_block(body, next);
        }
        Stmt::ForIn {
            pattern,
            object,
            body,
            ..
        } => {
            renumber_pattern(pattern, next);
            renumber_expr(object, next);
            renumber_block(body, next);
        }
        Stmt::Labeled { statement, .. } => renumber_stmt(statement, next),
        Stmt::Switch {
            value,
            cases,
            default,
            ..
        } => {
            renumber_expr(value, next);
            for case in cases {
                renumber_expr(&mut case.value, next);
                renumber_block(&mut case.body, next);
            }
            if let Some(default) = default {
                renumber_block(default, next);
            }
        }
        Stmt::Return { value, .. } => {
            if let Some(value) = value {
                renumber_expr(value, next);
            }
        }
        Stmt::Break { .. } | Stmt::Continue { .. } => {}
        Stmt::Throw { value, .. } => renumber_expr(value, next),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            renumber_block(body, next);
            if let Some(catch) = catch {
                renumber_pattern(&mut catch.pattern, next);
                renumber_block(&mut catch.body, next);
            }
            if let Some(finally) = finally {
                renumber_block(finally, next);
            }
        }
        Stmt::With { object, body, .. } => {
            renumber_expr(object, next);
            renumber_block(body, next);
        }
    }
}

fn renumber_expr(expression: &mut Expr, next: &mut usize) {
    match expression {
        Expr::Int(..)
        | Expr::Long(..)
        | Expr::Float(..)
        | Expr::Bool(..)
        | Expr::Str(..)
        | Expr::Null(..)
        | Expr::Undefined(..)
        | Expr::Var(..)
        | Expr::JsxTag { .. } => {}
        Expr::Template(parts, _) => {
            for part in parts {
                if let TemplatePart::Expr(expression) = part {
                    renumber_expr(expression, next);
                }
            }
        }
        Expr::Array(entries, _) => {
            for entry in entries {
                match entry {
                    ArrayEntry::Value(value) | ArrayEntry::Spread(value, _) => {
                        renumber_expr(value, next)
                    }
                }
            }
        }
        Expr::Object(entries, _) => {
            for entry in entries {
                match entry {
                    ObjectEntry::Field { value, .. } | ObjectEntry::Spread { value, .. } => {
                        renumber_expr(value, next)
                    }
                }
            }
        }
        Expr::Member { object, .. }
        | Expr::OptionalMember { object, .. }
        | Expr::Await { value: object, .. }
        | Expr::NonNull { value: object, .. }
        | Expr::Delete { target: object, .. }
        | Expr::Unary { value: object, .. }
        | Expr::Update { target: object, .. } => renumber_expr(object, next),
        Expr::Index { object, index, .. } | Expr::OptionalIndex { object, index, .. } => {
            renumber_expr(object, next);
            renumber_expr(index, next);
        }
        Expr::Call { callee, args, .. } | Expr::New { callee, args, .. } => {
            renumber_expr(callee, next);
            for arg in args {
                match arg {
                    CallArg::Value(value) | CallArg::Spread(value, _) => renumber_expr(value, next),
                }
            }
        }
        Expr::Ternary {
            condition,
            then_value,
            else_value,
            ..
        } => {
            renumber_expr(condition, next);
            renumber_expr(then_value, next);
            renumber_expr(else_value, next);
        }
        Expr::Closure {
            id, params, body, ..
        } => {
            *next += 1;
            *id = *next;
            for param in params {
                renumber_pattern(&mut param.pattern, next);
                if let Some(default) = &mut param.default {
                    renumber_expr(default, next);
                }
            }
            renumber_block(body, next);
        }
        Expr::Binary { left, right, .. } => {
            renumber_expr(left, next);
            renumber_expr(right, next);
        }
    }
}

fn operator_method_name(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Add => "__operator_add",
        BinaryOp::Sub => "__operator_sub",
        BinaryOp::Mul => "__operator_mul",
        BinaryOp::Div => "__operator_div",
        BinaryOp::Rem => "__operator_rem",
        BinaryOp::Pow => "__operator_pow",
        BinaryOp::Eq => "__operator_eq",
        BinaryOp::Ne => "__operator_ne",
        BinaryOp::Lt => "__operator_lt",
        BinaryOp::Le => "__operator_le",
        BinaryOp::Gt => "__operator_gt",
        BinaryOp::Ge => "__operator_ge",
        BinaryOp::BitAnd => "__operator_and",
        BinaryOp::BitOr => "__operator_or",
        BinaryOp::BitXor => "__operator_xor",
        BinaryOp::Shl => "__operator_shl",
        BinaryOp::Shr => "__operator_shr",
        BinaryOp::ShrU => "__operator_shru",
        BinaryOp::And | BinaryOp::Or | BinaryOp::Nullish => "",
    }
}

fn receiver_of(callee: &Expr) -> Option<Expr> {
    match callee {
        Expr::Member { object, .. }
        | Expr::OptionalMember { object, .. }
        | Expr::Index { object, .. }
        | Expr::OptionalIndex { object, .. } => Some((**object).clone()),
        _ => None,
    }
}

fn fresh_decorator_id() -> usize {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(1_000_000);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn decorator_path(path: &[String], span: Span) -> Expr {
    let mut expression = Expr::Var(path[0].clone(), span);
    for name in &path[1..] {
        expression = Expr::Member {
            object: Box::new(expression),
            name: name.clone(),
            span,
        };
    }
    expression
}

fn make_call(callee: Expr, args: Vec<CallArg>, span: Span) -> Expr {
    Expr::Call {
        callee: Box::new(callee),
        args,
        type_args: Vec::new(),
        optional: false,
        span,
    }
}

fn apply_decorator(decorator: &crate::ast::Decorator, value: Expr) -> Expr {
    let mut factory = decorator_path(&decorator.path, decorator.span);
    if !decorator.args.is_empty() {
        factory = make_call(factory, decorator.args.clone(), decorator.span);
    }
    make_call(factory, vec![CallArg::Value(value)], decorator.span)
}

fn decorate_function(function: &mut Function, returns_value: bool) -> Result<(), Error> {
    if function.decorators.is_empty() {
        return Ok(());
    }
    if function.external {
        return Err(Error::new(
            function.span,
            "decorators cannot be applied to extern functions",
        ));
    }
    let body = function
        .body
        .clone()
        .ok_or_else(|| Error::new(function.span, "decorated function needs a body"))?;
    let mut body = body;
    let mut implementation_params = Vec::new();
    let mut wrapper_params = Vec::new();
    let mut forward = Vec::new();
    let mut prologue = Vec::new();
    for (index, param) in function.params.iter().enumerate() {
        let name = param
            .pattern
            .name()
            .map(|name| name.to_string())
            .unwrap_or_else(|| format!("__decorated_arg{index}"));
        if param.rest {
            let rest_ty = match &param.ty {
                Ty::Array(_) => param.ty.clone(),
                other => Ty::Array(Box::new(other.clone())),
            };
            let rest_name = format!("__decorated_rest{index}");
            implementation_params.push(Param {
                pattern: Pattern::Name(rest_name.clone(), param.span),
                ty: rest_ty.clone(),
                default: None,
                rest: false,
                span: param.span,
            });
            wrapper_params.push(Param {
                pattern: Pattern::Name(name.clone(), param.span),
                ty: rest_ty.clone(),
                default: None,
                rest: true,
                span: param.span,
            });
            forward.push(CallArg::Value(Expr::Var(name, param.span)));
            prologue.push(Stmt::Let {
                pattern: param.pattern.clone(),
                mutable: false,
                ty: Some(rest_ty),
                value: Expr::Var(rest_name, param.span),
                span: param.span,
            });
        } else {
            implementation_params.push(param.clone());
            wrapper_params.push(Param {
                pattern: Pattern::Name(name.clone(), param.span),
                ty: param.ty.clone(),
                default: param.default.clone(),
                rest: false,
                span: param.span,
            });
            forward.push(CallArg::Value(Expr::Var(name, param.span)));
        }
    }
    if !prologue.is_empty() {
        prologue.append(&mut body.statements);
        body.statements = prologue;
    }
    let implementation = Expr::Closure {
        id: fresh_decorator_id(),
        params: implementation_params,
        ret: function.ret.clone(),
        body,
        is_async: function.is_async,
        dynamic_this: false,
        this_ty: None,
        span: function.span,
    };
    let mut value = implementation;
    for decorator in function.decorators.iter().rev() {
        value = apply_decorator(decorator, value);
    }
    let decorated = "__juno_decorated".to_string();
    let mut statements = vec![Stmt::Let {
        pattern: Pattern::Name(decorated.clone(), function.span),
        mutable: false,
        ty: None,
        value,
        span: function.span,
    }];
    let call = make_call(Expr::Var(decorated, function.span), forward, function.span);
    statements.push(if returns_value {
        Stmt::Return {
            value: Some(call),
            span: function.span,
        }
    } else {
        Stmt::Expr(call)
    });
    function.params = wrapper_params;
    function.body = Some(Block {
        statements,
        span: function.span,
    });
    function.decorators.clear();
    Ok(())
}

fn decorate_class_fields(class: &mut ClassDecl) -> Result<(), Error> {
    if class.fields.iter().all(|field| field.decorators.is_empty()) {
        return Ok(());
    }
    let mut statements = Vec::new();
    for field in &class.fields {
        if field.decorators.is_empty() {
            continue;
        }
        let read = Expr::Member {
            object: Box::new(Expr::Var("this".to_string(), field.span)),
            name: field.name.clone(),
            span: field.span,
        };
        let mut value = read.clone();
        for decorator in field.decorators.iter().rev() {
            value = apply_decorator(decorator, value);
        }
        statements.push(Stmt::Assign {
            target: read,
            value,
            span: field.span,
        });
    }
    if class.constructor.is_none() {
        class.constructor = Some(Function {
            name: "constructor".to_string(),
            type_params: Vec::new(),
            params: Vec::new(),
            ret: Ty::Unit,
            body: Some(Block {
                statements: Vec::new(),
                span: class.span,
            }),
            exported: false,
            external: false,
            is_async: false,
            decorators: Vec::new(),
            span: class.span,
        });
    }
    let constructor = class.constructor.as_mut().expect("constructor exists");
    let body = constructor
        .body
        .as_mut()
        .ok_or_else(|| Error::new(class.span, "decorated class field needs a constructor body"))?;
    let insert_at = if matches!(
        body.statements.first(),
        Some(Stmt::Expr(Expr::Call { callee, .. }))
            if matches!(callee.as_ref(), Expr::Var(name, _) if name == "super")
    ) {
        1
    } else {
        0
    };
    body.statements.splice(insert_at..insert_at, statements);
    Ok(())
}

fn decorate_class(class: &mut ClassDecl) -> Result<(), Error> {
    let decorators = std::mem::take(&mut class.decorators);
    if decorators.is_empty() {
        return Ok(());
    }
    let mut statements = Vec::new();
    for decorator in &decorators {
        let mut factory = decorator_path(&decorator.path, decorator.span);
        if !decorator.args.is_empty() {
            factory = make_call(factory, decorator.args.clone(), decorator.span);
        }
        let call = make_call(
            factory,
            vec![CallArg::Value(Expr::Var(
                "this".to_string(),
                decorator.span,
            ))],
            decorator.span,
        );
        statements.push(Stmt::Expr(call));
    }
    if let Some(constructor) = &mut class.constructor {
        if let Some(body) = &mut constructor.body {
            statements.append(&mut body.statements);
            body.statements = statements;
        } else {
            return Err(Error::new(
                class.span,
                "decorated class needs a constructor body",
            ));
        }
    } else {
        class.constructor = Some(Function {
            name: "constructor".to_string(),
            type_params: Vec::new(),
            params: Vec::new(),
            ret: Ty::Unit,
            body: Some(Block {
                statements,
                span: class.span,
            }),
            exported: false,
            external: false,
            is_async: false,
            decorators: Vec::new(),
            span: class.span,
        });
    }
    Ok(())
}

fn apply_decorators(program: &mut Program) -> Result<(), Error> {
    for function in &mut program.functions {
        decorate_function(function, true)?;
    }
    for class in &mut program.classes {
        decorate_class_fields(class)?;
        decorate_class(class)?;
        if let Some(constructor) = &mut class.constructor {
            decorate_function(constructor, false)?;
        }
        for method in &mut class.methods {
            decorate_function(method, true)?;
        }
    }
    Ok(())
}
