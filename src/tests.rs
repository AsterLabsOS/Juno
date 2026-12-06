use crate::ast::{Expr, Stmt};
use crate::avm::format::Module;
use crate::avm::package::Package;
use crate::{ProjectConfig, sdk};
use std::path::{Path, PathBuf};

fn sdk_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("sdk")
}

fn load_sdk() -> sdk::Sdk {
    sdk::load(&sdk_root()).expect("fixture sdk")
}

fn manifest(permissions: &str) -> String {
    format!(
        "manifest-version = 1\n\
         id = \"com.example.test\"\n\
         name = \"Test\"\n\
         version = \"1.0.0\"\n\
         publisher = \"Test\"\n\
         entry = \"app.main\"\n\
         runtime = \"avm1\"\n\
         min-os = \"0.1\"\n\
         maximum-memory = 16777216\n\
         {permissions}"
    )
}

fn compile(source: &str) -> crate::CompiledModule {
    crate::build::compile_source(source, &load_sdk()).expect("compile")
}

fn parsed_module(compiled: &crate::CompiledModule) -> Module {
    Module::parse(&compiled.module).expect("module verifies")
}

fn callee_path(expression: &Expr) -> Option<Vec<String>> {
    match expression {
        Expr::Var(name, _) => Some(vec![name.clone()]),
        Expr::Member { object, name, .. } => {
            let mut path = callee_path(object)?;
            path.push(name.clone());
            Some(path)
        }
        _ => None,
    }
}

#[test]
fn compiles_javascript_like_syntax() {
    let source = "
        export function main(): number {
            const base = 40;
            let extra = 2;
            extra = extra + 0;
            return base + extra;
        }
    ";
    let compiled = compile(source);
    let module = parsed_module(&compiled);
    assert!(module.export("main").is_some());
    assert!(compiled.exports.contains(&"main".to_string()));
}

#[test]
fn rejects_legacy_fn_and_type_names() {
    let source = "
        fn add(a: Int, b: Int) -> Int {
            return a + b;
        }

        export fn main() -> Int {
            return add(19, 23);
        }
    ";
    assert!(crate::build::compile_source(source, &load_sdk()).is_err());
}

#[test]
fn semicolons_are_optional_between_common_statements() {
    let source = "
        type Base = { id: number }
        type User = Base & { username: string }

        export function main(): number {
            const user: User = { id: 1, username: \"a\" }
            return user.id
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn resolves_structural_intersection_types() {
    let source = "
        type Account = { id: number };
        type User = Account & { username: string };

        export function main(): number {
            const user: User = { id: 7, username: \"aster\" };
            return user.id;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn identical_nested_types_from_different_aliases_intersect() {
    let source = "
        type A = { inner: { a: number } };
        type B = { inner: { a: number } };
        type C = A & B;

        export function main(): number {
            const value: C = { inner: { a: 1 } };
            return value.inner.a;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn projects_extra_fields_when_assigning_to_a_narrower_type() {
    let source = "
        type User = { username: string };

        export function main(): number {
            const user: User = { username: \"aster\", hidden: 99 };
            return user.username.length;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn reshapes_nested_objects_recursively() {
    let source = "
        type Inner = { a: number };
        type Outer = { inner: Inner };

        export function main(): number {
            const value: Outer = { inner: { a: 1, z: 2 } };
            return value.inner.a;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn postfix_array_types_and_prefix_array_types_are_equivalent() {
    let source = "
        function count(values: string[]): number {
            return values.length;
        }

        export function main(): number {
            const values: number[] = [1, 2, 3];
            const names: [string] = [\"a\", \"b\"];
            return values[0] + count(names);
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn object_fields_named_length_are_not_confused_with_array_length() {
    let source = "
        export function main(): number {
            const record = { length: 7 };
            return record.length;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_object_and_array_literals_with_member_access() {
    let source = "
        export function main(): number {
            const values = [1, 2, 3];
            values[1] = 5;
            const record = { name: \"aster\", count: values[1] };
            return record.count + values.length;
        }
    ";
    let compiled = compile(source);
    let module = parsed_module(&compiled);
    assert!(module.export("main").is_some());
}

#[test]
fn compiles_object_spread_of_an_object_literal() {
    let source = "
        type Base = { a: number };
        type Both = Base & { b: string };

        export function main(): number {
            const value: Both = { ...{ a: 1 }, b: \"x\" };
            return value.a;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn namespace_imports_support_member_calls() {
    let source = "
        import * as ui from \"os:ui\";

        export function main(): number {
            return ui.width() + ui.height();
        }
    ";
    let compiled = compile(source);
    let module = parsed_module(&compiled);
    assert!(module.export("main").is_some());
    assert_eq!(compiled.permissions, vec!["ui.window".to_string()]);
}

#[test]
fn jsx_lowers_to_the_default_aster_factory() {
    let source = "
        export function main(): number {
            const element = <div id=\"root\">hello {1}</div>;
            return 0;
        }
    ";
    let compiled = compile(source);
    let module = parsed_module(&compiled);
    assert!(
        module
            .imports
            .iter()
            .any(|import| import.interface == "aster.ui" && import.method == "create_element"),
        "JSX should import the Aster UI factory"
    );
    assert!(compiled.permissions.contains(&"ui.window".to_string()));
}

#[test]
fn jsx_fragments_lower_to_the_fragment_helper() {
    let source = "
        export function main(): number {
            const element = <>hello</>;
            return 0;
        }
    ";
    let compiled = compile(source);
    let module = parsed_module(&compiled);
    assert!(
        module
            .imports
            .iter()
            .any(|import| import.interface == "aster.ui" && import.method == "create_fragment"),
        "fragments should import the Aster fragment helper"
    );
}

#[test]
fn jsx_factory_path_comes_from_juno_json() {
    let config = ProjectConfig::from_json(
        r#"{ "target": "aster", "ui": { "factory": "MyUI.h", "fragment": "MyUI.frag" } }"#,
    )
    .expect("config");
    let program = crate::parser::parse_with_jsx(
        "export function main() { const element = <div/>; return 0; }",
        &config.jsx(),
    )
    .expect("parse");
    let statement = &program.functions[0].body.as_ref().expect("body").statements[0];
    let Stmt::Let { value, .. } = statement else {
        panic!("expected a let statement");
    };
    let Expr::Call { callee, .. } = value else {
        panic!("expected a lowered call");
    };
    assert_eq!(
        callee_path(callee),
        Some(vec!["MyUI".to_string(), "h".to_string()])
    );
}

#[test]
fn jsx_component_tags_are_passed_by_name() {
    let program = crate::parser::parse(
        "export function main() { const element = <Button label=\"go\" />; return 0; }",
    )
    .expect("parse");
    let statement = &program.functions[0].body.as_ref().expect("body").statements[0];
    let Stmt::Let { value, .. } = statement else {
        panic!("expected a let statement");
    };
    let Expr::Call { args, .. } = value else {
        panic!("expected a lowered call");
    };
    assert!(matches!(
        &args[0],
        crate::ast::CallArg::Value(Expr::JsxTag { name, .. }) if name == "Button"
    ));
}

#[test]
fn jsx_props_and_children_are_arrays() {
    let program = crate::parser::parse(
        "export function main() { const element = <Button label=\"go\">click</Button>; return 0; }",
    )
    .expect("parse");
    let statement = &program.functions[0].body.as_ref().expect("body").statements[0];
    let Stmt::Let { value, .. } = statement else {
        panic!("expected a let statement");
    };
    let Expr::Call { callee, args, .. } = value else {
        panic!("expected a lowered call");
    };
    assert_eq!(
        callee_path(callee),
        Some(vec!["AsterUI".to_string(), "createElement".to_string()])
    );
    assert_eq!(args.len(), 3);
    assert!(matches!(
        args[1],
        crate::ast::CallArg::Value(Expr::Array(..))
    ));
    assert!(matches!(
        args[2],
        crate::ast::CallArg::Value(Expr::Array(..))
    ));
}

#[test]
fn builds_a_package_and_checks_permissions() {
    let source = "
        import { readFileSync } from \"os:fs\";
        export function main(): number {
            const value = readFileSync(\"app://data/notes.txt\");
            return 0;
        }
    ";
    let permissions = "[[permissions]]\nkind = \"files.read\"\nreason = \"Read app data\"\n";
    let package =
        crate::build_package(source, &manifest(permissions), &sdk_root()).expect("build package");
    let package = Package::parse(&package).expect("package parses");
    assert_eq!(package.manifest.id, "com.example.test");
    assert!(package.entry_module().is_some());
}

#[test]
fn rejects_a_capability_the_manifest_does_not_declare() {
    let source = "
        import { readFileSync } from \"os:fs\";
        export function main(): number {
            const value = readFileSync(\"app://data/notes.txt\");
            return 0;
        }
    ";
    let error = crate::build_package(source, &manifest(""), &sdk_root()).expect_err("must reject");
    assert!(error.to_string().contains("files.read"), "{error}");
}

#[test]
fn unknown_targets_are_rejected() {
    let config = ProjectConfig::from_json(r#"{ "target": "wasm" }"#).expect("config");
    let sdk = load_sdk();
    let error = crate::build::compile_source_with_config(
        "export function main(): number { return 0; }",
        &sdk,
        &config,
    )
    .expect_err("must reject");
    assert!(error.to_string().contains("unknown compilation target"));
}

#[test]
fn sdk_declarations_match_the_aster_vm_abi() {
    let sdk = load_sdk();
    let mut count = 0;
    for interface in sdk.modules() {
        for function in interface.functions.values() {
            let spec = crate::avm::abi::resolve(&interface.interface, &function.name)
                .unwrap_or_else(|| {
                    panic!(
                        "SDK exposes {}.{} but the Aster target does not enforce it",
                        interface.interface, function.name
                    )
                });
            assert_eq!(spec.params, function.params.len());
            let expected = match spec.result {
                crate::avm::abi::HostResult::Unit => crate::Ty::Unit,
                crate::avm::abi::HostResult::I32 => crate::Ty::Int,
                crate::avm::abi::HostResult::I64 => crate::Ty::Long,
                crate::avm::abi::HostResult::Bool => crate::Ty::Bool,
                crate::avm::abi::HostResult::String => crate::Ty::String,
                crate::avm::abi::HostResult::AnyRef => {
                    count += 1;
                    continue;
                }
            };
            assert_eq!(function.ret, expected);
            count += 1;
        }
    }
    assert!(count >= 10, "expected a useful SDK surface");
}

#[test]
fn aster_is_the_only_target_and_uses_managed_memory() {
    let targets = crate::compilation::available_targets();
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].name, "aster");
    assert_eq!(
        targets[0].memory_model,
        crate::compilation::target::MemoryModel::TracingGc
    );
}

#[test]
fn parses_juno_json_defaults_and_overrides() {
    let default = ProjectConfig::from_json("{}").expect("default");
    assert_eq!(default.target, "aster");
    assert_eq!(default.ui_factory, "AsterUI.createElement");

    let custom = ProjectConfig::from_json(
        r#"{ "target": "aster", "ui": { "factory": "UI.h", "fragment": "UI.fragment" } }"#,
    )
    .expect("custom");
    assert_eq!(custom.ui_factory, "UI.h");
    assert_eq!(custom.ui_fragment, "UI.fragment");
}

#[test]
fn builds_a_project_from_juno_json() {
    let root = std::env::temp_dir().join(format!(
        "juno-project-test-{}-{}",
        std::process::id(),
        unique()
    ));
    let src = root.join("src");
    std::fs::create_dir_all(&src).expect("create project");
    std::fs::write(
        root.join("juno.json"),
        r#"{ "target": "aster", "ui": { "factory": "AsterUI.createElement", "fragment": "AsterUI.createFragment" } }"#,
    )
    .expect("juno.json");
    std::fs::write(root.join("manifest.toml"), manifest("")).expect("manifest");
    std::fs::write(
        src.join("main.juno"),
        "export function main(): number { return 0; }",
    )
    .expect("source");

    let output = crate::build_project(
        &root,
        &crate::BuildOptions {
            sdk_root: sdk_root(),
            out: None,
        },
    )
    .expect("build project");
    assert!(output.package.is_file());
    let bytes = std::fs::read(&output.package).expect("read package");
    Package::parse(&bytes).expect("package parses");

    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn imports_css_as_a_compile_time_string() {
    let root = std::env::temp_dir().join(format!(
        "juno-css-test-{}-{}",
        std::process::id(),
        unique()
    ));
    let src = root.join("src");
    let components = src.join("components");
    std::fs::create_dir_all(&components).expect("create project");
    std::fs::write(
        root.join("juno.json"),
        r#"{ "target": "aster", "ui": { "factory": "AsterUI.createElement", "fragment": "AsterUI.createFragment" } }"#,
    )
    .expect("juno.json");
    std::fs::write(root.join("manifest.toml"), manifest("")).expect("manifest");
    std::fs::write(
        components.join("button.css"),
        ".button { background: #101010; }",
    )
    .expect("css");
    std::fs::write(
        src.join("main.juno"),
        "import { css as buttonCss } from \"./components/button.css\";\nexport function main(): number { return buttonCss().length; }",
    )
    .expect("main");

    let output = crate::build_project(
        &root,
        &crate::BuildOptions {
            sdk_root: sdk_root(),
            out: None,
        },
    )
    .expect("build project");
    let bytes = std::fs::read(&output.package).expect("read package");
    Package::parse(&bytes).expect("package parses");

    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn compiles_array_methods_and_extension_methods() {
    let source = "
        function first(values: number[]): number {
            return values[0];
        }

        export function main(): number {
            const values: number[] = [1, 2];
            values.push(3);
            values.pop();
            values.unshift(0);
            values.shift();
            values.push(4);
            return values.length + first(values);
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_for_do_while_switch_match_and_ternary() {
    let source = "
        export function main(): number {
            let sum = 0;
            for (let i = 0; i < 10; i = i + 1) {
                sum = sum + i;
            }
            let j = 0;
            do { j = j + 1; } while (j < 3);
            const value = sum == 45 ? j : 0;
            switch (value) {
                case 3: return match_value(value);
                default: return 0;
            }
        }

        function match_value(value: number): number {
            match (value) {
                case 3: return 7;
                default: return 0;
            }
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_bitwise_compound_and_update_operators() {
    let source = "
        export function main(): number {
            let value = 0xF0 & 0x0F;
            value |= 0x01;
            value ^= 0x03;
            value <<= 2;
            value >>= 1;
            value = ~value;
            value += 1;
            value -= 1;
            value *= 2;
            value /= 2;
            value %= 97;
            value++;
            ++value;
            value--;
            --value;
            return value;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_destructuring_and_rest_patterns() {
    let source = "
        type Point = { x: number, y: number };

        export function main(): number {
            const point: Point = { x: 1, y: 2 };
            const { x, y } = point;
            const [a, b, ...rest] = [3, 4, 5, 6];
            return x + y + a + b + rest.length;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_rest_and_default_parameters() {
    let source = "
        function sum(base: number = 10, ...values: number[]): number {
            let total = base;
            for (const value of values) {
                total = total + value;
            }
            return total;
        }

        export function main(): number {
            return sum(1, 2, 3) + sum();
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_null_optional_chaining_and_nullish_coalescing() {
    let source = "
        type User = { name: string };

        function maybe(flag: boolean): User | null {
            if (flag) { return { name: \"aster\" }; }
            return null;
        }

        export function main(): number {
            const user = maybe(false);
            const name = user?.name ?? \"none\";
            return name.length;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_with_statements() {
    let source = "
        type Point = { x: number, y: number };
        export function main(): number {
            const point: Point = { x: 1, y: 2 };
            with (point) {
                x = x + 1;
                return x + y;
            }
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn finally_runs_on_return_and_break() {
    let return_source = "
        export function main(): number {
            let value = 0;
            try { return 1; } finally { value = 2; }
        }
    ";
    assert!(
        parsed_module(&compile(return_source))
            .export("main")
            .is_some()
    );

    let break_source = "
        export function main(): number {
            let value = 0;
            outer: while (true) {
                try { break outer; } finally { value = 5; }
            }
            return value;
        }
    ";
    assert!(
        parsed_module(&compile(break_source))
            .export("main")
            .is_some()
    );
}

#[test]
fn compiles_conditional_template_literal_and_mapped_types() {
    let source = "
        type IsString<T> = T extends string ? number : boolean;
        type User = { id: number, name: string };
        type Flags = { [K in keyof User]: boolean };
        type Name = `user-${string}`;

        export function main(): number {
            const first: IsString<string> = 1;
            const second: IsString<number> = true;
            const flags: Flags = { id: true, name: false };
            const name: Name = \"user-a\";
            return first + (second ? 1 : 0) + (flags.id ? 1 : 0) + name.length;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_namespace_declarations() {
    let source = "
        namespace Math {
            export function add(a: number, b: number): number { return a + b; }
        }

        export function main(): number {
            return Math.add(1, 2);
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_super_constructor_calls() {
    let source = "
        class Base {
            value: number = 1;
            constructor(start: number) { this.value = start; }
        }

        class Derived extends Base {
            constructor(start: number) { super(start + 1); }
        }

        export function main(): number {
            const derived = new Derived(2);
            return derived.value;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_for_in_labeled_loops_and_delete() {
    let source = "
        type Point = { x: number, y: number };

        export function main(): number {
            const point: Point = { x: 1, y: 2 };
            let count = 0;
            for (const key in point) {
                count = count + key.length;
            }

            const map = new Map<string, number>();
            map.set(\"a\", 1);
            const removed = delete map[\"a\"];

            outer: for (let i = 0; i < 3; i = i + 1) {
                for (let j = 0; j < 3; j = j + 1) {
                    if (j == 1) { continue outer; }
                    if (i == 2) { break outer; }
                    count = count + 1;
                }
            }
            return count + (removed ? 1 : 0);
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_tagged_template_literals() {
    let source = "
        function tag(strings: string[], value: number): number {
            return strings[0].length + value;
        }

        export function main(): number {
            const result = tag`value=${5}`;
            return result;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn rejects_assignment_to_readonly_object_fields() {
    let source = "
        type User = { readonly id: number };
        export function main(): number {
            const user: User = { id: 1 };
            user.id = 2;
            return user.id;
        }
    ";
    let error = crate::build::compile_source(source, &load_sdk())
        .expect_err("assignment to a readonly field must fail");
    assert!(error.to_string().contains("readonly"), "{error}");
}

#[test]
fn compiles_destructuring_defaults() {
    let source = "
        type Point = { x?: number, y?: number };

        export function main(): number {
            const point: Point = {};
            const { x = 1, y = 2 } = point;
            const [a = 3, b = 4] = [];
            return x + y + a + b;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_non_null_assertions_exponentiation_and_logical_assignment() {
    let source = "
        export function main(): number {
            let value: number | null = null;
            value ??= 2;
            let flag = false;
            flag ||= true;
            flag &&= true;
            const power = 2 ** 3;
            return value! + power + (flag ? 1 : 0);
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_interfaces_implements_readonly_and_keyof() {
    let source = "
        interface Named { name: string }
        type NamedKey = keyof Named;

        class User implements Named {
            readonly name: string;
            constructor(name: string) { this.name = name; }
        }

        export function main(): number {
            const key: NamedKey = \"name\";
            const user: Named = new User(\"aster\");
            return user.name.length + key.length;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn union_member_access_works_when_layouts_agree() {
    let source = "
        type A = { id: number, name: string };
        type B = { id: number, name: string, extra: string };
        function choose(flag: boolean): A | B {
            if (flag) { return { id: 1, name: \"a\" }; }
            return { id: 2, name: \"b\", extra: \"x\" };
        }
        export function main(): number {
            const value = choose(false);
            return value.id + value.name.length;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_optional_method_and_call_chains() {
    let source = "
        class Box {
            value: number = 1;
            get(): number { return this.value; }
        }

        function maybe(flag: boolean): Box | null {
            return flag ? new Box() : null;
        }

        export function main(): number {
            const box = maybe(false);
            const callback: (() => number) | null = null;
            return (box?.get() ?? 0) + (callback?.() ?? 0);
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_template_literals() {
    let source = "
        export function main(): number {
            const name = \"Aster\";
            const count = 3;
            const message = `Hello, ${name}! ${count}`;
            return message.length;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_classes_construction_and_method_calls() {
    let source = "
        class Counter {
            value: number = 0;
            constructor(start: number) { this.value = start; }
            add(amount: number): number {
                this.value = this.value + amount;
                return this.value;
            }
        }

        export function main(): number {
            const counter = new Counter(2);
            counter.add(3);
            return counter.value;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_enum_payload_pattern_matching() {
    let source = "
        enum Maybe { None, Some(number) }

        function unwrap(value: Maybe): number {
            match (value) {
                case Maybe.Some(item): return item;
                case Maybe.None: return 0;
            }
        }

        export function main(): number {
            return unwrap(Maybe.Some(42));
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_simple_and_payload_enums() {
    let source = "
        enum Color { Red, Green, Blue }
        enum Maybe { None, Some(number) }

        export function main(): number {
            const color = Color.Green;
            const value = Maybe.Some(42);
            switch (color) {
                case Color.Red: return 1;
                case Color.Green: return value.p0;
                default: return 3;
            }
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_maps() {
    let source = "
        export function main(): number {
            const map = new Map<string, number>();
            map.set(\"a\", 1);
            map.set(\"b\", 2);
            if (map.has(\"a\")) {
                return map.get(\"a\") ?? 0;
            }
            return map.size;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_closures_and_first_class_functions() {
    let source = "
        function makeAdder(base: number): (number) => number {
            return (value: number): number => base + value;
        }

        export function main(): number {
            const add = makeAdder(10);
            return add(5);
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_async_await_and_try_catch() {
    let source = "
        async function compute(): number {
            return 42;
        }

        async function run(): number {
            try {
                return await compute();
            } catch (error) {
                return 0;
            }
        }

        export function main(): number {
            const task = run();
            return 0;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_generic_type_aliases_and_functions() {
    let source = "
        type Box<T> = { value: T };

        function identity<T>(value: T): T {
            return value;
        }

        export function main(): number {
            const number: number = identity(5);
            const box: Box<number> = { value: number };
            return box.value;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_user_modules_and_import_aliases() {
    let root = std::env::temp_dir().join(format!(
        "juno-module-test-{}-{}",
        std::process::id(),
        unique()
    ));
    let src = root.join("src");
    std::fs::create_dir_all(&src).expect("create project");
    std::fs::write(
        root.join("juno.json"),
        r#"{ "target": "aster", "ui": { "factory": "AsterUI.createElement", "fragment": "AsterUI.createFragment" } }"#,
    )
    .expect("juno.json");
    std::fs::write(root.join("manifest.toml"), manifest("")).expect("manifest");
    std::fs::write(
        src.join("util.juno"),
        "export function add(a: number, b: number): number { return a + b; }",
    )
    .expect("util");
    std::fs::write(
        src.join("main.juno"),
        "import { add as plus } from \"./util.juno\";\nexport function main(): number { return plus(1, 2); }",
    )
    .expect("main");

    let output = crate::build_project(
        &root,
        &crate::BuildOptions {
            sdk_root: sdk_root(),
            out: None,
        },
    )
    .expect("build project");
    let bytes = std::fs::read(&output.package).expect("read package");
    Package::parse(&bytes).expect("package parses");

    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn compiles_user_module_namespace_imports() {
    let root = std::env::temp_dir().join(format!(
        "juno-namespace-test-{}-{}",
        std::process::id(),
        unique()
    ));
    let src = root.join("src");
    std::fs::create_dir_all(&src).expect("create project");
    std::fs::write(
        root.join("juno.json"),
        r#"{ "target": "aster", "ui": { "factory": "AsterUI.createElement", "fragment": "AsterUI.createFragment" } }"#,
    )
    .expect("juno.json");
    std::fs::write(root.join("manifest.toml"), manifest("")).expect("manifest");
    std::fs::write(
        src.join("util.juno"),
        "export function add(a: number, b: number): number { return a + b; }",
    )
    .expect("util");
    std::fs::write(
        src.join("main.juno"),
        "import * as util from \"./util.juno\";\nexport function main(): number { return util.add(1, 2); }",
    )
    .expect("main");

    let output = crate::build_project(
        &root,
        &crate::BuildOptions {
            sdk_root: sdk_root(),
            out: None,
        },
    )
    .expect("build project");
    let bytes = std::fs::read(&output.package).expect("read package");
    Package::parse(&bytes).expect("package parses");
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn compiles_aliases_of_destructured_and_defaulted_functions() {
    let root = std::env::temp_dir().join(format!(
        "juno-alias-test-{}-{}",
        std::process::id(),
        unique()
    ));
    let src = root.join("src");
    std::fs::create_dir_all(&src).expect("create project");
    std::fs::write(
        root.join("juno.json"),
        r#"{ "target": "aster", "ui": { "factory": "AsterUI.createElement", "fragment": "AsterUI.createFragment" } }"#,
    )
    .expect("juno.json");
    std::fs::write(root.join("manifest.toml"), manifest("")).expect("manifest");
    std::fs::write(
        src.join("util.juno"),
        "export function greet({ name }: { name: string }, punctuation: string = \"!\"): string { return name + punctuation; }",
    )
    .expect("util");
    std::fs::write(
        src.join("main.juno"),
        "import { greet as hello } from \"./util.juno\";\nexport function main(): number { return hello({ name: \"A\" }).length; }",
    )
    .expect("main");

    let output = crate::build_project(
        &root,
        &crate::BuildOptions {
            sdk_root: sdk_root(),
            out: None,
        },
    )
    .expect("build project");
    let bytes = std::fs::read(&output.package).expect("read package");
    Package::parse(&bytes).expect("package parses");
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn compiles_jsx_function_components() {
    let source = "
        function Button(props: any, children: any[]): any {
            return children;
        }

        export function main(): number {
            const element = <Button label=\"go\">click</Button>;
            return 0;
        }
    ";
    let compiled = compile(source);
    let module = parsed_module(&compiled);
    assert!(
        module
            .imports
            .iter()
            .any(|import| import.interface == "aster.ui" && import.method == "create_element")
    );
}

#[test]
fn compiles_decorated_functions_and_classes() {
    let source = "
        function wrap<T>(value: T): T { return value; }

        @wrap
        function add(a: number, b: number): number { return a + b; }

        @wrap
        class Counter {
            value: number;
            @wrap
            constructor(value: number) { this.value = value; }
            @wrap
            bump(): number { return this.value + 1; }
        }

        export function main(): number {
            const counter = new Counter(add(1, 2));
            return counter.bump();
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_operator_overloads() {
    let source = "
        class Vec {
            x: number;
            constructor(x: number) { this.x = x; }
            operator +(other: Vec): Vec { return new Vec(this.x + other.x); }
            operator -(other: Vec): Vec { return new Vec(this.x - other.x); }
            operator ==(other: Vec): boolean { return this.x == other.x; }
            operator -(): Vec { return new Vec(0 - this.x); }
        }

        export function main(): number {
            const a = new Vec(3);
            const b = new Vec(2);
            const sum = a + b;
            const difference = sum - b;
            const negated = -difference;
            if (a == b) { return 0; }
            return negated.x;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn monomorphizes_generic_functions_and_classes() {
    let source = "
        function identity<T>(value: T): T { return value; }

        function apply<T>(value: T, callback: (T) => T): T {
            return callback(value);
        }

        function double(value: number): number { return value * 2; }

        function addSame<T>(left: T, right: T): T { return left + right; }

        class Box<T> {
            value: T;
            constructor(value: T) { this.value = value; }
            get(): T { return this.value; }
        }

        export function main(): number {
            const number = identity(5);
            const doubled = apply(number, double);
            const summed = addSame(2, 3);
            return new Box<number>(doubled + summed - 5).get();
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_dynamic_this_for_function_expressions() {
    let source = "
        export function main(): number {
            const counter = {
                value: 1,
                add: function(this: { value: number }, by: number): number {
                    this.value = this.value + by;
                    return this.value;
                }
            };
            return counter.add(2);
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_aliases_of_rest_functions() {
    let root = std::env::temp_dir().join(format!(
        "juno-rest-alias-test-{}-{}",
        std::process::id(),
        unique()
    ));
    let src = root.join("src");
    std::fs::create_dir_all(&src).expect("create project");
    std::fs::write(
        root.join("juno.json"),
        r#"{ "target": "aster", "ui": { "factory": "AsterUI.createElement", "fragment": "AsterUI.createFragment" } }"#,
    )
    .expect("juno.json");
    std::fs::write(root.join("manifest.toml"), manifest("")).expect("manifest");
    std::fs::write(
        src.join("util.juno"),
        "export function sum(base: number = 0, ...values: number[]): number { let total = base; for (const value of values) { total += value; } return total; }",
    )
    .expect("util");
    std::fs::write(
        src.join("main.juno"),
        "import { sum as total } from \"./util.juno\";\nexport function main(): number { return total(1, 2, 3); }",
    )
    .expect("main");

    let output = crate::build_project(
        &root,
        &crate::BuildOptions {
            sdk_root: sdk_root(),
            out: None,
        },
    )
    .expect("build project");
    let bytes = std::fs::read(&output.package).expect("read package");
    Package::parse(&bytes).expect("package parses");
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn compiles_decorators_on_rest_and_fields() {
    let source = "
        function pass<T>(value: T): T { return value; }

        @pass
        function total(base: number, ...values: number[]): number {
            let result = base;
            for (const value of values) { result += value; }
            return result;
        }

        function twice(value: number): number { return value * 2; }

        class Counter {
            @twice value: number = 3;
        }

        export function main(): number {
            const counter = new Counter();
            return total(1, 2, 3) + counter.value;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_super_with_rest_arguments() {
    let source = "
        class Base {
            total: number = 0;
            constructor(base: number, ...values: number[]) {
                this.total = base;
                for (const value of values) { this.total += value; }
            }
        }

        class Derived extends Base {
            constructor() { super(1, 2, 3); }
        }

        export function main(): number {
            const value = new Derived();
            return value.total;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn derives_not_equal_from_operator_equal() {
    let source = "
        class Vec {
            x: number;
            constructor(x: number) { this.x = x; }
            operator ==(other: Vec): boolean { return this.x == other.x; }
            operator <(other: Vec): boolean { return this.x < other.x; }
        }

        export function main(): number {
            const a = new Vec(1);
            const b = new Vec(2);
            if (a != b && a < b && b >= a) { return 1; }
            return 0;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn typed_this_function_types_accept_function_expressions() {
    let source = "
        type Counter = {
            value: number,
            add: (this: Counter, number) => number
        };

        export function main(): number {
            const counter: Counter = {
                value: 1,
                add: function (this: Counter, by: number): number {
                    this.value = this.value + by;
                    return this.value;
                }
            };
            return counter.add(2);
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_index_operator_overloads() {
    let source = "
        class Grid {
            values: number[];
            constructor() { this.values = [1, 2, 3]; }
            operator [](index: number): number { return this.values[index]; }
            operator []=(index: number, value: number): void {
                this.values[index] = value;
            }
        }

        export function main(): number {
            const grid = new Grid();
            grid[1] = 5;
            return grid[0] + grid[1];
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn with_fields_extend_into_closures() {
    let source = "
        type Point = { x: number, y: number };

        export function main(): number {
            const point: Point = { x: 4, y: 2 };
            with (point) {
                const read = (): number => x + y;
                const bump = (): number => {
                    x = x + 1;
                    return x;
                };
                const nested = (): () => number => (): number => x;
                return read() + bump() + nested()();
            }
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn exports_generic_functions() {
    let source = "
        export function identity<T>(value: T): T { return value; }

        export function main(): number {
            return identity(3);
        }
    ";
    let compiled = compile(source);
    let module = parsed_module(&compiled);
    assert!(module.export("identity<number>").is_some());
    assert!(module.export("identity").is_none());
    assert!(module.export("main").is_some());
}

#[test]
fn exports_multiple_generic_specializations() {
    let source = "
        export function identity<T>(value: T): T { return value; }

        export function main(): number {
            const number = identity(3);
            const text = identity<string>(\"x\");
            return number + text.length;
        }
    ";
    let compiled = compile(source);
    let module = parsed_module(&compiled);
    assert!(module.export("identity<number>").is_some());
    assert!(module.export("identity<string>").is_some());
    assert!(module.export("identity").is_none());
    assert!(module.export("main").is_some());
}

#[test]
fn compiles_generic_base_class_specializations() {
    let source = "
        class Base<T> {
            value: T;
            constructor(value: T) { this.value = value; }
            get(): T { return this.value; }
        }

        class NumberBox extends Base<number> {
            constructor(value: number) { super(value); }
        }

        class GenericBox<T> extends Base<T> {
            constructor(value: T) { super(value); }
        }

        class NamedBox<V> extends Base {
            constructor(value: V) { super(value); }
        }

        export function main(): number {
            const numberBox = new NumberBox(4);
            const genericBox = new GenericBox<number>(5);
            const namedBox = new NamedBox<number>(6);
            return numberBox.get() + genericBox.get() + namedBox.get();
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn compiles_task_cancellation_methods() {
    let source = "
        async function work(): number { return 1; }

        export function main(): number {
            const task = work();
            const wasCancelled = task.isCancelled();
            const cancelled = task.cancel();
            if (wasCancelled) { return 1; }
            return cancelled ? 2 : 0;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn evaluates_template_literal_types() {
    let good = r#"
        type Route = `user-${number}`;
        type Prefixed = `id-${string}`;

        export function main(): number {
            const route: Route = "user-42";
            const prefixed: Prefixed = "id-abc";
            return route.length + prefixed.length;
        }
    "#;
    let compiled = compile(good);
    assert!(parsed_module(&compiled).export("main").is_some());

    let bad = r#"
        type Route = `user-${number}`;
        export function main(): number {
            const route: Route = "admin-42";
            return 0;
        }
    "#;
    assert!(crate::build::compile_source(bad, &load_sdk()).is_err());
}

fn unique() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

#[test]
fn compiles_tuple_types_and_destructuring() {
    let source = "
        function pair(value: number): [number, string] {
            return [value, \"ok\"];
        }
        export function main(): number {
            const [count, label] = pair(2);
            return count + label.length;
        }
    ";
    let compiled = compile(source);
    assert!(parsed_module(&compiled).export("main").is_some());
}

#[test]
fn resolves_aster_library_modules() {
    let root = std::env::temp_dir().join(format!(
        "juno-library-test-{}-{}",
        std::process::id(),
        unique()
    ));
    let src = root.join("src");
    std::fs::create_dir_all(&src).expect("create project");
    std::fs::write(
        root.join("juno.json"),
        r#"{ "target": "aster", "ui": { "factory": "AsterUI.createElement", "fragment": "AsterUI.createFragment" } }"#,
    )
    .expect("juno.json");
    std::fs::write(root.join("manifest.toml"), manifest("")).expect("manifest");
    std::fs::write(
        src.join("main.juno"),
        "import { value } from \"aster:probe\";\nexport function main(): number { return value(); }",
    )
    .expect("main");

    let output = crate::build_project(
        &root,
        &crate::BuildOptions {
            sdk_root: sdk_root(),
            out: None,
        },
    )
    .expect("build project");
    let bytes = std::fs::read(&output.package).expect("read package");
    Package::parse(&bytes).expect("package parses");
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn compiles_string_slicing() {
    let source = "
        export function main(): number {
            const text: string = \"aster\";
            const trimmed: string = text.substring(0, text.length - 1);
            return trimmed.length;
        }
    ";
    let compiled = compile(source);
    let module = parsed_module(&compiled);
    assert!(module.export("main").is_some());
}

#[test]
fn adjacent_string_slices_keep_distinct_results() {
    // Regression: substring allocated its result last and then reset the temp
    // cursor, so the second call could reuse the first result register. A
    // concatenation of two slices then read the same value twice and produced
    // an empty string, which made Backspace wipe an entire field.
    let source = r#"
        export function main(): number {
            const text: string = "hello";
            const next: string = text.substring(0, 4) + text.substring(5);
            return next.length;
        }
    "#;
    let compiled = compile(source);
    let module = parsed_module(&compiled);
    let entry = module.export("main").expect("main").function as usize;
    let code = &module.codes[entry];

    let mut slices = Vec::new();
    let mut concat = None;
    for instr in code {
        match instr.op {
            crate::avm::isa::Op::StringSlice => slices.push(instr.rd),
            crate::avm::isa::Op::StringConcat => concat = Some((instr.ra, instr.rb)),
            _ => {}
        }
    }

    assert_eq!(slices.len(), 2, "expected two slice results");
    let (left, right) = concat.expect("string concatenation");
    assert_eq!((left, right), (slices[0], slices[1]));
    assert_ne!(left, right, "the second slice must not overwrite the first");
}
