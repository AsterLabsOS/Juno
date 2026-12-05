//! Structural type resolution and assignability.
//!
//! Juno object types are structural sets of fields. `&` merges the field sets of
//! object types, which gives the requested:
//!
//! ```text
//! type User = SomeOtherType & { username: string }
//! ```
//!
//! Fields are canonicalised by name. That makes the AVM struct layout stable: a
//! field's index is derived from its position in the sorted field list, so two
//! values with the same fields always have the same runtime layout.

use crate::ast::{
    ClassDecl, EnumDecl, Field, Pattern, Program, Span, TemplateTypePart, Ty, TypeAlias,
};
use crate::error::Error;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default)]
pub struct TypeTable {
    aliases: BTreeMap<String, TypeAlias>,
    /// Class instance types are registered as structural objects.
    classes: BTreeMap<String, ClassDecl>,
    class_fields: BTreeMap<String, Vec<Field>>,
    /// Fields for `Class<...>` specialisations, computed on demand.
    specialized_classes: RefCell<BTreeMap<String, Vec<Field>>>,
    specialized_meta: RefCell<BTreeMap<String, (String, Vec<Ty>)>>,
    enums: BTreeMap<String, EnumDecl>,
    enum_fields: BTreeMap<String, Vec<Field>>,
}

impl TypeTable {
    pub fn new(program: &Program) -> Result<Self, Error> {
        let mut aliases = BTreeMap::new();
        for alias in &program.types {
            if aliases.insert(alias.name.clone(), alias.clone()).is_some() {
                return Err(Error::new(
                    alias.span,
                    format!("duplicate type '{}'", alias.name),
                ));
            }
        }
        let mut classes = BTreeMap::new();
        for class in &program.classes {
            classes.insert(class.name.clone(), class.clone());
        }
        let mut class_fields = BTreeMap::new();
        let class_names: Vec<String> = classes.keys().cloned().collect();
        for name in class_names {
            let mut seen = Vec::new();
            let fields = merge_class_fields_env(&classes, &name, &BTreeMap::new(), &mut seen)?;
            class_fields.insert(name, fields);
        }
        let mut enums = BTreeMap::new();
        let mut enum_fields = BTreeMap::new();
        for enumeration in &program.enums {
            let mut fields = vec![Field {
                name: "tag".to_string(),
                ty: Ty::Int,
                optional: false,
                readonly: false,
                span: enumeration.span,
            }];
            let max_payload = enumeration
                .variants
                .iter()
                .map(|variant| variant.payload.len())
                .max()
                .unwrap_or(0);
            for index in 0..max_payload {
                let mut payload_types = Vec::new();
                for variant in &enumeration.variants {
                    if let Some(ty) = variant.payload.get(index) {
                        payload_types.push(ty.clone());
                    }
                }
                let ty = if payload_types
                    .iter()
                    .all(|candidate| candidate == &payload_types[0])
                {
                    payload_types[0].clone()
                } else {
                    Ty::Any
                };
                fields.push(Field {
                    name: format!("p{index}"),
                    ty,
                    optional: false,
                    readonly: false,
                    span: enumeration.span,
                });
            }
            enum_fields.insert(enumeration.name.clone(), fields);
            enums.insert(enumeration.name.clone(), enumeration.clone());
        }
        Ok(Self {
            aliases,
            classes,
            class_fields,
            specialized_classes: RefCell::new(BTreeMap::new()),
            specialized_meta: RefCell::new(BTreeMap::new()),
            enums,
            enum_fields,
        })
    }

    pub fn alias(&self, name: &str) -> Option<&TypeAlias> {
        self.aliases.get(name)
    }

    pub fn class(&self, name: &str) -> Option<&ClassDecl> {
        self.classes.get(name)
    }

    pub fn class_fields(&self, name: &str) -> Option<Vec<Field>> {
        if let Some(fields) = self.class_fields.get(name) {
            return Some(fields.clone());
        }
        self.specialized_classes.borrow().get(name).cloned()
    }

    /// Register a concrete instantiation of a generic class and return its
    /// runtime class type.
    pub fn specialize_class(&self, name: &str, args: &[Ty]) -> Result<Ty, Error> {
        let Some(class) = self.classes.get(name) else {
            return Err(Error::plain(format!("unknown class '{name}'")));
        };
        if class.type_params.len() != args.len() {
            return Err(Error::new(
                class.span,
                format!(
                    "generic class '{}' needs {} type arguments, got {}",
                    name,
                    class.type_params.len(),
                    args.len()
                ),
            ));
        }
        let mangled = class_type_name(name, args);
        self.register_class_specialization(name, args, &mangled)?;
        Ok(Ty::Class(mangled))
    }

    fn register_class_specialization(
        &self,
        name: &str,
        args: &[Ty],
        mangled: &str,
    ) -> Result<(), Error> {
        if self.specialized_classes.borrow().contains_key(mangled) {
            return Ok(());
        }
        let mut env = BTreeMap::new();
        if let Some(class) = self.classes.get(name) {
            if class.type_params.len() != args.len() {
                return Err(Error::new(
                    class.span,
                    format!(
                        "generic class '{}' needs {} type arguments, got {}",
                        name,
                        class.type_params.len(),
                        args.len()
                    ),
                ));
            }
            for (param, arg) in class.type_params.iter().zip(args) {
                env.insert(param.clone(), arg.clone());
            }
        }
        let mut seen = Vec::new();
        let raw = merge_class_fields_env(&self.classes, name, &env, &mut seen)?;
        let mut fields = Vec::with_capacity(raw.len());
        for field in raw {
            fields.push(Field {
                name: field.name,
                ty: self.resolve_with(&field.ty, &env)?,
                optional: field.optional,
                readonly: field.readonly,
                span: field.span,
            });
        }
        self.specialized_classes
            .borrow_mut()
            .insert(mangled.to_string(), fields);
        self.specialized_meta
            .borrow_mut()
            .insert(mangled.to_string(), (name.to_string(), args.to_vec()));
        Ok(())
    }

    pub fn class_specialization(&self, name: &str) -> Option<(String, Vec<Ty>)> {
        self.specialized_meta.borrow().get(name).cloned()
    }

    pub fn enums(&self) -> impl Iterator<Item = &EnumDecl> {
        self.enums.values()
    }

    /// Resolve aliases, generics, unions, and intersections into concrete types.
    pub fn resolve(&self, ty: &Ty) -> Result<Ty, Error> {
        self.resolve_with(ty, &BTreeMap::new())
    }

    pub fn resolve_with(&self, ty: &Ty, env: &BTreeMap<String, Ty>) -> Result<Ty, Error> {
        self.resolve_inner(ty, env, &mut Vec::new())
    }

    fn resolve_inner(
        &self,
        ty: &Ty,
        env: &BTreeMap<String, Ty>,
        seen: &mut Vec<String>,
    ) -> Result<Ty, Error> {
        match ty {
            Ty::Named(name) => {
                if let Some(primitive) = Ty::from_name(name) {
                    return Ok(primitive);
                }
                if let Some(bound) = env.get(name) {
                    return Ok(bound.clone());
                }
                if seen.iter().any(|item| item == name) {
                    return Err(Error::plain(format!("recursive type alias '{name}'")));
                }
                if let Some(alias) = self.aliases.get(name) {
                    if !alias.params.is_empty() {
                        return Err(Error::new(
                            alias.span,
                            format!(
                                "generic type '{}' needs {} type arguments",
                                name,
                                alias.params.len()
                            ),
                        ));
                    }
                    seen.push(name.clone());
                    let resolved = self.resolve_inner(&alias.ty, env, seen);
                    seen.pop();
                    return resolved;
                }
                if self.classes.contains_key(name) {
                    return Ok(Ty::Class(name.clone()));
                }
                if self.enums.contains_key(name) {
                    return Ok(Ty::Enum(name.clone()));
                }
                Err(Error::plain(format!(
                    "unknown type '{name}'; declare it with `type {name} = ...`"
                )))
            }
            Ty::Generic(name) => env
                .get(name)
                .cloned()
                .ok_or_else(|| Error::plain(format!("unbound generic type parameter '{name}'"))),
            Ty::StringLiteral(value) => Ok(Ty::StringLiteral(value.clone())),
            Ty::Template(parts) => {
                let mut resolved = Vec::with_capacity(parts.len());
                for part in parts {
                    resolved.push(match part {
                        TemplateTypePart::Text(text) => TemplateTypePart::Text(text.clone()),
                        TemplateTypePart::Type(ty) => {
                            TemplateTypePart::Type(Box::new(self.resolve_inner(ty, env, seen)?))
                        }
                    });
                }
                Ok(Ty::Template(resolved))
            }
            Ty::KeyOf(inner) => {
                let inner = self.resolve_inner(inner, env, seen)?;
                let mut keys = self.keys_of(&inner);
                keys.sort();
                keys.dedup();
                if keys.is_empty() {
                    Ok(Ty::String)
                } else if keys.len() == 1 {
                    Ok(Ty::StringLiteral(keys.pop().expect("one key")))
                } else {
                    Ok(Ty::Union(keys.into_iter().map(Ty::StringLiteral).collect()))
                }
            }
            Ty::Applied { name, args } => {
                let args = args
                    .iter()
                    .map(|arg| self.resolve_inner(arg, env, seen))
                    .collect::<Result<Vec<_>, _>>()?;
                match name.as_str() {
                    "Array" => {
                        if args.len() != 1 {
                            return Err(Error::plain("Array needs one type argument"));
                        }
                        return Ok(Ty::Array(Box::new(args[0].clone())));
                    }
                    "Map" | "Task" | "Promise" => {
                        return Ok(Ty::Applied {
                            name: name.clone(),
                            args,
                        });
                    }
                    _ => {}
                }
                if self.classes.contains_key(name) {
                    let mangled = class_type_name(name, &args);
                    self.register_class_specialization(name, &args, &mangled)?;
                    return Ok(Ty::Class(mangled));
                }
                let Some(alias) = self.aliases.get(name) else {
                    return Err(Error::plain(format!("unknown generic type '{name}'")));
                };
                if alias.params.len() != args.len() {
                    return Err(Error::new(
                        alias.span,
                        format!(
                            "generic type '{}' needs {} type arguments, got {}",
                            name,
                            alias.params.len(),
                            args.len()
                        ),
                    ));
                }
                let mut bound = env.clone();
                for (param, arg) in alias.params.iter().zip(args) {
                    bound.insert(param.clone(), arg);
                }
                self.resolve_inner(&alias.ty, &bound, seen)
            }
            Ty::Object(fields) => {
                let mut resolved = Vec::with_capacity(fields.len());
                let mut names = BTreeMap::new();
                for field in fields {
                    let field_ty = self.resolve_inner(&field.ty, env, seen)?;
                    if let Some(existing) = names.get(&field.name) {
                        let existing: &Field = existing;
                        if existing.ty != field_ty || existing.optional != field.optional {
                            return Err(Error::new(
                                field.span,
                                format!("conflicting duplicate field '{}'", field.name),
                            ));
                        }
                    }
                    names.insert(field.name.clone(), field.clone());
                    resolved.push(Field {
                        name: field.name.clone(),
                        ty: field_ty,
                        optional: field.optional,
                        readonly: field.readonly,
                        span: field.span,
                    });
                }
                resolved.sort_by(|a, b| a.name.cmp(&b.name));
                Ok(Ty::Object(resolved))
            }
            Ty::Array(element) => Ok(Ty::Array(Box::new(self.resolve_inner(element, env, seen)?))),
            Ty::Tuple(elements) => Ok(Ty::Tuple(
                elements
                    .iter()
                    .map(|element| self.resolve_inner(element, env, seen))
                    .collect::<Result<Vec<_>, _>>()?,
            )),
            Ty::Intersection(parts) => {
                let mut merged: BTreeMap<String, Field> = BTreeMap::new();
                let mut any = false;
                for part in parts {
                    let part = self.resolve_inner(part, env, seen)?;
                    any = true;
                    match part {
                        Ty::Object(fields) => {
                            for field in fields {
                                if let Some(existing) = merged.get(&field.name) {
                                    if existing.ty != field.ty {
                                        return Err(Error::new(
                                            field.span,
                                            format!(
                                                "intersection gives field '{}' both {} and {}",
                                                field.name,
                                                existing.ty.name(),
                                                field.ty.name()
                                            ),
                                        ));
                                    }
                                    // A field is optional only when every
                                    // contributor marks it optional.
                                    if !field.optional {
                                        let mut required = existing.clone();
                                        required.optional = false;
                                        merged.insert(field.name.clone(), required);
                                    }
                                } else {
                                    merged.insert(field.name.clone(), field);
                                }
                            }
                        }
                        other => {
                            return Err(Error::plain(format!(
                                "intersection operands must be object types, but one is {}",
                                other.name()
                            )));
                        }
                    }
                }
                if !any {
                    return Err(Error::plain("empty intersection type"));
                }
                Ok(Ty::Object(merged.into_values().collect()))
            }
            Ty::Union(parts) => {
                let mut resolved = Vec::new();
                let mut seen_types = BTreeSet::new();
                for part in parts {
                    let part = self.resolve_inner(part, env, seen)?;
                    match part {
                        Ty::Any => return Ok(Ty::Any),
                        Ty::Union(inner) => {
                            for item in inner {
                                if seen_types.insert(item.name()) {
                                    resolved.push(item);
                                }
                            }
                        }
                        other => {
                            if seen_types.insert(other.name()) {
                                resolved.push(other);
                            }
                        }
                    }
                }
                if resolved.len() == 1 {
                    Ok(resolved.pop().expect("one union member"))
                } else if resolved
                    .iter()
                    .all(|part| matches!(part, Ty::String | Ty::StringLiteral(_) | Ty::Template(_)))
                {
                    Ok(Ty::String)
                } else {
                    Ok(Ty::Union(resolved))
                }
            }
            Ty::Function {
                params,
                ret,
                dynamic_this,
            } => Ok(Ty::Function {
                params: params
                    .iter()
                    .map(|param| self.resolve_inner(param, env, seen))
                    .collect::<Result<Vec<_>, _>>()?,
                ret: Box::new(self.resolve_inner(ret, env, seen)?),
                dynamic_this: *dynamic_this,
            }),
            Ty::Conditional {
                check,
                extends,
                then_ty,
                else_ty,
            } => {
                let check = self.resolve_inner(check, env, seen)?;
                let extends = self.resolve_inner(extends, env, seen)?;
                if self.assignable_resolved(&check, &extends).is_ok() {
                    self.resolve_inner(then_ty, env, seen)
                } else {
                    self.resolve_inner(else_ty, env, seen)
                }
            }
            Ty::Mapped { param, keys, value } => {
                let keys = self.resolve_inner(keys, env, seen)?;
                let key_list = match keys {
                    Ty::Union(parts) => parts,
                    Ty::StringLiteral(_) => vec![keys],
                    other => {
                        return Err(Error::plain(format!(
                            "mapped type keys must be string literals, not {}",
                            other.name()
                        )));
                    }
                };
                let mut fields = Vec::new();
                for key in key_list {
                    let Ty::StringLiteral(name) = &key else {
                        return Err(Error::plain("mapped type keys must be string literals"));
                    };
                    let mut bound = env.clone();
                    bound.insert(param.clone(), key.clone());
                    let ty = self.resolve_inner(value, &bound, seen)?;
                    fields.push(Field {
                        name: name.clone(),
                        ty,
                        optional: false,
                        readonly: false,
                        span: Span::new(0, 0),
                    });
                }
                fields.sort_by(|a, b| a.name.cmp(&b.name));
                Ok(Ty::Object(fields))
            }
            primitive => Ok(primitive.clone()),
        }
    }

    /// Resolve a list of fields into a canonical object type.
    pub fn object(&self, fields: Vec<Field>) -> Result<Ty, Error> {
        self.resolve(&Ty::Object(fields))
    }

    pub fn field(&self, ty: &Ty, name: &str) -> Option<(usize, Ty)> {
        match ty {
            Ty::Object(fields) => fields
                .iter()
                .enumerate()
                .find(|(_, field)| field.name == name)
                .map(|(index, field)| (index, field.ty.clone())),
            Ty::Class(class_name) => self
                .class_fields(class_name)?
                .iter()
                .enumerate()
                .find(|(_, field)| field.name == name)
                .map(|(index, field)| (index, field.ty.clone())),
            Ty::Enum(enum_name) => self
                .enum_fields
                .get(enum_name)?
                .iter()
                .enumerate()
                .find(|(_, field)| field.name == name)
                .map(|(index, field)| (index, field.ty.clone())),
            Ty::Union(parts) => {
                // Union values are normalised to the first object member's
                // layout by `coerce`, so its field index is the runtime index.
                let first = parts
                    .iter()
                    .find(|part| matches!(part, Ty::Object(_) | Ty::Class(_)))?;
                let (index, ty) = self.field(first, name)?;
                for part in parts {
                    if matches!(part, Ty::Null | Ty::Undefined) {
                        continue;
                    }
                    self.field(part, name)?;
                }
                Some((index, ty))
            }
            _ => None,
        }
    }

    pub fn field_readonly(&self, ty: &Ty, name: &str) -> bool {
        match ty {
            Ty::Object(fields) => fields
                .iter()
                .find(|field| field.name == name)
                .map(|field| field.readonly)
                .unwrap_or(false),
            Ty::Union(parts) => parts.iter().any(|part| self.field_readonly(part, name)),
            _ => false,
        }
    }

    pub fn field_optional(&self, ty: &Ty, name: &str) -> Option<bool> {
        match ty {
            Ty::Object(fields) => fields
                .iter()
                .find(|field| field.name == name)
                .map(|field| field.optional),
            Ty::Class(class_name) => self.class_fields(class_name).map(|fields| {
                fields
                    .iter()
                    .find(|field| field.name == name)
                    .map(|field| field.optional)
                    .unwrap_or(false)
            }),
            Ty::Enum(enum_name) => self
                .enum_fields
                .get(enum_name)
                .map(|fields| fields.iter().any(|field| field.name == name)),
            Ty::Union(parts) => {
                let mut optional = false;
                for part in parts {
                    if matches!(part, Ty::Null | Ty::Undefined) {
                        continue;
                    }
                    let value = self.field_optional(part, name)?;
                    optional = optional || value;
                }
                Some(optional)
            }
            _ => None,
        }
    }

    pub fn keys_of(&self, ty: &Ty) -> Vec<String> {
        match ty {
            Ty::Object(fields) => fields.iter().map(|field| field.name.clone()).collect(),
            Ty::Class(name) => self
                .class_fields(name)
                .map(|fields| fields.iter().map(|field| field.name.clone()).collect())
                .unwrap_or_default(),
            Ty::Enum(name) => self
                .enums
                .get(name)
                .map(|enumeration| {
                    enumeration
                        .variants
                        .iter()
                        .map(|variant| variant.name.clone())
                        .collect()
                })
                .unwrap_or_default(),
            Ty::Union(parts) => {
                let mut keys = Vec::new();
                for part in parts {
                    keys.extend(self.keys_of(part));
                }
                keys
            }
            _ => Vec::new(),
        }
    }

    /// Check structural assignability and report a useful reason.
    pub fn assignable(&self, from: &Ty, to: &Ty) -> Result<(), String> {
        let from = self.resolve(from).map_err(|error| error.message)?;
        let to = self.resolve(to).map_err(|error| error.message)?;
        self.assignable_resolved(&from, &to)
    }

    fn assignable_resolved(&self, from: &Ty, to: &Ty) -> Result<(), String> {
        if from == to || matches!(to, Ty::Any) || matches!(from, Ty::Any) {
            return Ok(());
        }
        if let Ty::Union(to_parts) = to {
            for part in to_parts {
                if self.assignable_resolved(from, part).is_ok() {
                    return Ok(());
                }
            }
            return Err(format!("{} is not any of {}", from.name(), to.name()));
        }
        if let Ty::Union(from_parts) = from {
            for part in from_parts {
                self.assignable_resolved(part, to)?;
            }
            return Ok(());
        }
        match (from, to) {
            (Ty::Class(class_name), Ty::Object(to)) => {
                let from = self
                    .class_fields(class_name)
                    .ok_or_else(|| format!("unknown class '{class_name}'"))?;
                for expected in to {
                    let Some(actual) = from.iter().find(|field| field.name == expected.name) else {
                        if expected.optional {
                            continue;
                        }
                        return Err(format!("missing field '{}'", expected.name));
                    };
                    if actual.optional && !expected.optional {
                        return Err(format!("field '{}' may be undefined", expected.name));
                    }
                    self.assignable_resolved(&actual.ty, &expected.ty)
                        .map_err(|reason| format!("field '{}': {reason}", expected.name))?;
                }
                Ok(())
            }
            (Ty::Object(from), Ty::Object(to)) => {
                for expected in to {
                    let Some(actual) = from.iter().find(|field| field.name == expected.name) else {
                        if expected.optional {
                            continue;
                        }
                        return Err(format!("missing field '{}'", expected.name));
                    };
                    if actual.optional && !expected.optional {
                        return Err(format!("field '{}' may be undefined", expected.name));
                    }
                    self.assignable_resolved(&actual.ty, &expected.ty)
                        .map_err(|reason| format!("field '{}': {reason}", expected.name))?;
                }
                Ok(())
            }
            // Arrays are invariant: the compiler does not rewrite every element
            // when an array is assigned, so a narrower element type would make
            // reads unsound.
            (Ty::Array(_), Ty::Array(_)) => {
                Err(format!("cannot assign {} to {}", from.name(), to.name()))
            }
            (Ty::Tuple(from_elements), Ty::Tuple(to_elements)) => {
                if from_elements.len() != to_elements.len() {
                    return Err(format!(
                        "cannot assign {} to {}",
                        from.name(),
                        to.name()
                    ));
                }
                for (index, (from_element, to_element)) in
                    from_elements.iter().zip(to_elements).enumerate()
                {
                    self.assignable_resolved(from_element, to_element)
                        .map_err(|reason| format!("tuple element {index}: {reason}"))?;
                }
                Ok(())
            }
            (Ty::Tuple(from_elements), Ty::Array(to_element)) => {
                for element in from_elements {
                    self.assignable_resolved(element, to_element)?;
                }
                Ok(())
            }
            (Ty::StringLiteral(text), Ty::Template(parts)) => {
                if template_matches(text, parts) {
                    Ok(())
                } else {
                    Err(format!(
                        "string literal \"{text}\" does not match {}",
                        Ty::Template(parts.clone()).name()
                    ))
                }
            }
            (Ty::String, Ty::Template(_)) => Err(format!(
                "{} may not match the template-literal type",
                from.name()
            )),
            (Ty::Template(_), Ty::String) => Ok(()),
            (Ty::StringLiteral(_), Ty::String) => Ok(()),
            (Ty::String, Ty::StringLiteral(_)) => Ok(()),
            (Ty::StringLiteral(a), Ty::StringLiteral(b)) => {
                if a == b {
                    Ok(())
                } else {
                    Err(format!("string literal \"{a}\" is not \"{b}\""))
                }
            }
            (Ty::KeyOf(_), _) | (_, Ty::KeyOf(_)) => Err("unresolved `keyof` type".to_string()),
            (Ty::Conditional { .. }, _) | (_, Ty::Conditional { .. }) => {
                Err("unresolved conditional type".to_string())
            }
            (Ty::Mapped { .. }, _) | (_, Ty::Mapped { .. }) => {
                Err("unresolved mapped type".to_string())
            }
            (Ty::Class(a), Ty::Class(b)) => {
                if a == b {
                    Ok(())
                } else {
                    Err(format!("cannot assign class {a} to class {b}"))
                }
            }
            (Ty::Enum(a), Ty::Enum(b)) => {
                if a == b {
                    Ok(())
                } else {
                    Err(format!("cannot assign enum {a} to enum {b}"))
                }
            }
            (Ty::Function { .. }, Ty::Function { .. }) => {
                Err(format!("cannot assign {} to {}", from.name(), to.name()))
            }
            (Ty::Applied { name: a, args: aa }, Ty::Applied { name: b, args: ba }) => {
                if a != b || aa.len() != ba.len() {
                    return Err(format!("cannot assign {} to {}", from.name(), to.name()));
                }
                for (left, right) in aa.iter().zip(ba) {
                    self.assignable_resolved(left, right)?;
                }
                Ok(())
            }
            (Ty::Null | Ty::Undefined, _) => {
                Err(format!("cannot assign {} to {}", from.name(), to.name()))
            }
            _ => Err(format!("cannot assign {} to {}", from.name(), to.name())),
        }
    }

    /// The common type of an array literal, or `any` when elements differ.
    pub fn common_type(&self, values: &[Ty]) -> Ty {
        let Some(first) = values.first() else {
            return Ty::Any;
        };
        if values.iter().all(|value| value == first) {
            first.clone()
        } else if values
            .iter()
            .all(|value| matches!(value, Ty::String | Ty::StringLiteral(_) | Ty::Template(_)))
        {
            Ty::String
        } else {
            Ty::Any
        }
    }

    /// Bind a pattern's names to one type. Used by destructuring and `for...of`.
    pub fn bind_pattern(patterns: &Pattern, ty: &Ty, out: &mut Vec<(String, Ty, Span)>) {
        match patterns {
            Pattern::Name(name, span) => out.push((name.clone(), ty.clone(), *span)),
            Pattern::Default { pattern, .. } => Self::bind_pattern(pattern, ty, out),
            Pattern::Object { fields, rest, .. } => {
                if let Ty::Object(object_fields) = ty {
                    for (name, pattern, span) in fields {
                        if let Some(field) = object_fields.iter().find(|field| field.name == *name)
                        {
                            Self::bind_pattern(pattern, &field.ty, out);
                        } else {
                            out.push((name.clone(), Ty::Any, *span));
                        }
                    }
                    if let Some(rest) = rest
                        && let Pattern::Name(name, span) = rest.as_ref()
                    {
                        out.push((name.clone(), Ty::Any, *span));
                    }
                } else {
                    for (_, pattern, _) in fields {
                        Self::bind_pattern(pattern, &Ty::Any, out);
                    }
                    if let Some(rest) = rest
                        && let Pattern::Name(name, span) = rest.as_ref()
                    {
                        out.push((name.clone(), Ty::Any, *span));
                    }
                }
            }
            Pattern::Array { elements, rest, .. } => {
                let tuple_elements = match ty {
                    Ty::Tuple(elements) => Some(elements.clone()),
                    _ => None,
                };
                let element_ty = match ty {
                    Ty::Array(element) => (**element).clone(),
                    Ty::Tuple(elements) => elements.first().cloned().unwrap_or(Ty::Any),
                    _ => Ty::Any,
                };
                for (index, pattern) in elements.iter().enumerate() {
                    let bind_ty = match &tuple_elements {
                        Some(elements) => elements.get(index).cloned().unwrap_or(Ty::Any),
                        None => element_ty.clone(),
                    };
                    Self::bind_pattern(pattern, &bind_ty, out);
                }
                if let Some(rest) = rest
                    && let Pattern::Name(name, span) = rest.as_ref()
                {
                    out.push((name.clone(), Ty::Array(Box::new(element_ty)), *span));
                }
            }
        }
    }
}

pub fn class_type_name(name: &str, args: &[Ty]) -> String {
    let inner = args.iter().map(Ty::name).collect::<Vec<_>>().join(",");
    format!("{name}<{inner}>")
}

fn template_matches(text: &str, parts: &[TemplateTypePart]) -> bool {
    template_match_at(text.as_bytes(), parts, 0)
}

fn template_match_at(text: &[u8], parts: &[TemplateTypePart], offset: usize) -> bool {
    let Some(part) = parts.first() else {
        return offset == text.len();
    };
    match part {
        TemplateTypePart::Text(fragment) => {
            let fragment = fragment.as_bytes();
            offset + fragment.len() <= text.len()
                && &text[offset..offset + fragment.len()] == fragment
                && template_match_at(text, &parts[1..], offset + fragment.len())
        }
        TemplateTypePart::Type(ty) => match ty.as_ref() {
            Ty::String | Ty::Any => {
                for end in offset..=text.len() {
                    if template_match_at(text, &parts[1..], end) {
                        return true;
                    }
                }
                false
            }
            Ty::StringLiteral(literal) => {
                let literal = literal.as_bytes();
                offset + literal.len() <= text.len()
                    && &text[offset..offset + literal.len()] == literal
                    && template_match_at(text, &parts[1..], offset + literal.len())
            }
            Ty::Union(options) => options.iter().any(|option| {
                template_match_at(
                    text,
                    &[TemplateTypePart::Type(Box::new(option.clone()))]
                        .into_iter()
                        .chain(parts[1..].iter().cloned())
                        .collect::<Vec<_>>(),
                    offset,
                )
            }),
            Ty::Int | Ty::Long => {
                let end = scan_number(text, offset, false);
                end > offset && template_match_at(text, &parts[1..], end)
            }
            Ty::Float => {
                let end = scan_number(text, offset, true);
                end > offset && template_match_at(text, &parts[1..], end)
            }
            Ty::Bool => {
                let remaining = &text[offset..];
                if remaining.starts_with(b"true") {
                    template_match_at(text, &parts[1..], offset + 4)
                } else if remaining.starts_with(b"false") {
                    template_match_at(text, &parts[1..], offset + 5)
                } else {
                    false
                }
            }
            _ => false,
        },
    }
}

fn scan_number(text: &[u8], offset: usize, float: bool) -> usize {
    let mut index = offset;
    if index < text.len() && (text[index] == b'-' || text[index] == b'+') {
        index += 1;
    }
    let digits = index;
    while index < text.len() && text[index].is_ascii_digit() {
        index += 1;
    }
    if index == digits {
        return offset;
    }
    if float && index < text.len() && text[index] == b'.' {
        index += 1;
        while index < text.len() && text[index].is_ascii_digit() {
            index += 1;
        }
    }
    index
}

fn merge_class_fields_env(
    classes: &BTreeMap<String, ClassDecl>,
    name: &str,
    env: &BTreeMap<String, Ty>,
    seen: &mut Vec<String>,
) -> Result<Vec<Field>, Error> {
    if seen.iter().any(|item| item == name) {
        return Err(Error::plain(format!(
            "recursive class inheritance at '{name}'"
        )));
    }
    let class = classes
        .get(name)
        .ok_or_else(|| Error::plain(format!("unknown class '{name}'")))?;
    seen.push(name.to_string());
    let mut fields = if let Some(base_name) = &class.base {
        let base_class = classes
            .get(base_name)
            .ok_or_else(|| Error::plain(format!("unknown class '{base_name}'")))?;
        let mut base_env = BTreeMap::new();
        if !class.base_args.is_empty() {
            if class.base_args.len() != base_class.type_params.len() {
                return Err(Error::new(
                    class.span,
                    format!(
                        "base class '{}' needs {} type arguments, got {}",
                        base_name,
                        base_class.type_params.len(),
                        class.base_args.len()
                    ),
                ));
            }
            for (param, arg) in base_class.type_params.iter().zip(&class.base_args) {
                base_env.insert(param.clone(), substitute_type(arg, env));
            }
        } else {
            if class.type_params.len() < base_class.type_params.len() {
                return Err(Error::new(
                    class.span,
                    format!(
                        "generic base class '{}' needs explicit type arguments",
                        base_name
                    ),
                ));
            }
            for (index, param) in base_class.type_params.iter().enumerate() {
                let value = if let Some(value) = env.get(param) {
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
                base_env.insert(param.clone(), value);
            }
        }
        merge_class_fields_env(classes, base_name, &base_env, seen)?
    } else {
        Vec::new()
    };
    seen.pop();
    for field in &class.fields {
        if let Some(existing) = fields.iter().find(|existing| existing.name == field.name) {
            return Err(Error::new(
                field.span,
                format!(
                    "class '{name}' redeclares field '{}' from its base class ({})",
                    field.name,
                    existing.ty.name()
                ),
            ));
        }
        fields.push(Field {
            name: field.name.clone(),
            ty: substitute_type(&field.ty, env),
            optional: false,
            readonly: field.readonly,
            span: field.span,
        });
    }
    fields.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(fields)
}

fn substitute_type(ty: &Ty, env: &BTreeMap<String, Ty>) -> Ty {
    match ty {
        Ty::Named(name) | Ty::Generic(name) => match env.get(name) {
            Some(value) if value != ty => substitute_type(value, env),
            _ => ty.clone(),
        },
        Ty::Object(fields) => Ty::Object(
            fields
                .iter()
                .map(|field| {
                    let mut field = field.clone();
                    field.ty = substitute_type(&field.ty, env);
                    field
                })
                .collect(),
        ),
        Ty::Array(element) => Ty::Array(Box::new(substitute_type(element, env))),
        Ty::Template(parts) => Ty::Template(
            parts
                .iter()
                .map(|part| match part {
                    TemplateTypePart::Text(text) => TemplateTypePart::Text(text.clone()),
                    TemplateTypePart::Type(ty) => {
                        TemplateTypePart::Type(Box::new(substitute_type(ty, env)))
                    }
                })
                .collect(),
        ),
        Ty::Intersection(parts) => Ty::Intersection(
            parts
                .iter()
                .map(|part| substitute_type(part, env))
                .collect(),
        ),
        Ty::Union(parts) => Ty::Union(
            parts
                .iter()
                .map(|part| substitute_type(part, env))
                .collect(),
        ),
        Ty::Applied { name, args } => Ty::Applied {
            name: name.clone(),
            args: args.iter().map(|arg| substitute_type(arg, env)).collect(),
        },
        Ty::Function {
            params,
            ret,
            dynamic_this,
        } => Ty::Function {
            params: params
                .iter()
                .map(|param| substitute_type(param, env))
                .collect(),
            ret: Box::new(substitute_type(ret, env)),
            dynamic_this: *dynamic_this,
        },
        Ty::Conditional {
            check,
            extends,
            then_ty,
            else_ty,
        } => Ty::Conditional {
            check: Box::new(substitute_type(check, env)),
            extends: Box::new(substitute_type(extends, env)),
            then_ty: Box::new(substitute_type(then_ty, env)),
            else_ty: Box::new(substitute_type(else_ty, env)),
        },
        Ty::Mapped { param, keys, value } => Ty::Mapped {
            param: param.clone(),
            keys: Box::new(substitute_type(keys, env)),
            value: Box::new(substitute_type(value, env)),
        },
        _ => ty.clone(),
    }
}
