//! Local executor for the Code Mode pattern. One fresh QuickJS runtime per run.
//! There is no module loader, filesystem, process, network or environment binding.
//! The only host function is a JSON bridge to the caller's tool dispatcher.

use rquickjs::{CatchResultExt, Context, Function, Promise, Runtime, function::MutFn};
use serde_json::{Value, json};
use std::{
    cell::Cell,
    collections::HashSet,
    rc::Rc,
    time::{Duration, Instant},
};

const MAX_CALLS: usize = 64;
const MAX_INPUT: usize = 64 * 1024;
const MAX_RESULT: usize = 64 * 1024;
const MAX_TOOL_RESULT: usize = 1024 * 1024;
const MAX_CATALOG: usize = 2 * 1024 * 1024;
const JS_BUDGET: Duration = Duration::from_secs(2);

// Construct the snippet in a separate lexical scope. It receives the public API,
// never the raw host closure. Keep captured JSON functions intact if a snippet
// mutates its own globals. Catalog entries are data, never evaluated as source.
const RUNNER: &str = r#"
(async (source, catalog, invoke) => {
    "use strict";
    const {parse, stringify} = JSON;
    const specs = parse(catalog);
    const api = Object.create(null);
    api.search = (query = "") => {
        const term = String(query).toLowerCase();
        return specs.filter(t => (t.name + " " + t.description).toLowerCase().includes(term))
            .slice(0, 128).map(({name, description}) => ({name, description}));
    };
    api.describe = name => specs.find(t => t.name === name) ?? null;
    api.call = async (name, args = {}) => {
        const [ok, payload] = parse(invoke(name, stringify(args)));
        if (!ok) throw new Error(payload);
        return payload;
    };
    for (const {name} of specs) {
        if (!(name in api) && name !== "then" && name !== "toJSON") {
            api[name] = args => api.call(name, args);
        }
    }
    Object.freeze(api);
    const AsyncFunction = (async () => {}).constructor;
    const asFunction = /^(?:async\s*)?\(\s*(?:codemode\s*)?\)\s*=>/.test(source);
    const body = asFunction ? "return (\n" + source.replace(/;\s*$/, "") + "\n)(codemode)" : source;
    const run = new AsyncFunction("codemode", '"use strict";\n' + body);
    const value = await run(api);
    return stringify(value ?? null);
})
"#;

/// Run a JS async arrow function or function body. The dispatcher must enforce
/// its normal per-call approval, argument validation, cancellation and I/O
/// timeouts. Run on a blocking thread. Time waiting on host tools (including
/// user approval) is excluded from the JS budget. Calls run serially.
pub fn execute<F>(code: &str, tools: &[Value], mut dispatch: F) -> Result<Value, String>
where
    F: FnMut(&str, Value) -> Result<Value, String> + 'static,
{
    if code.trim().is_empty() || code.len() > MAX_INPUT {
        return Err("Code Mode expects 1–65536 bytes of JavaScript.".into());
    }
    let mut allowed = HashSet::new();
    let mut specs = Vec::new();
    for entry in tools {
        let tool = entry.get("function").unwrap_or(entry);
        let Some(name) = tool["name"].as_str() else {
            continue;
        };
        if matches!(name, "" | "codemode" | "code_mode" | "execute_code")
            || !allowed.insert(name.to_string())
        {
            continue;
        }
        // Explicit metadata projection prevents leaking transport settings.
        specs.push(json!({
            "name":name,
            "description":tool["description"].as_str().unwrap_or(""),
            "parameters":tool.get("parameters").unwrap_or(&tool["inputSchema"]),
        }));
    }
    let catalog = serde_json::to_string(&specs).map_err(|e| e.to_string())?;
    if catalog.len() > MAX_CATALOG {
        return Err("Code Mode tool catalog exceeds 2 MiB.".into());
    }

    let runtime = Runtime::new().map_err(|e| e.to_string())?;
    runtime.set_memory_limit(32 * 1024 * 1024);
    runtime.set_max_stack_size(256 * 1024);
    let deadline = Rc::new(Cell::new(Instant::now() + JS_BUDGET));
    let clock = deadline.clone();
    runtime.set_interrupt_handler(Some(Box::new(move || Instant::now() >= clock.get())));
    let context = Context::full(&runtime).map_err(|e| e.to_string())?;
    let clock = deadline.clone();
    let mut calls = 0;
    let bridge = MutFn::new(move |name: String, input: String| {
        let result = (|| -> Result<Value, String> {
            // This check belongs on the Rust side even with a frozen JS API.
            if !allowed.contains(&name) {
                return Err("Tool unavailable in Code Mode.".into());
            }
            if calls >= MAX_CALLS || Instant::now() >= clock.get() {
                return Err("Code Mode execution budget exhausted.".into());
            }
            if input.len() > MAX_INPUT {
                return Err("Tool input exceeds 64 KiB.".into());
            }
            let args: Value = serde_json::from_str(&input).map_err(|e| e.to_string())?;
            if !args.is_object() {
                return Err("Tool arguments must be a JSON object.".into());
            }
            calls += 1;
            let start = Instant::now();
            let result = dispatch(&name, args);
            clock.set(clock.get() + start.elapsed());
            result
        })();
        let reply = match result {
            Ok(value) => (true, value),
            Err(error) => (false, Value::String(error)),
        };
        let encoded = serde_json::to_string(&reply)
            .unwrap_or_else(|_| r#"[false,"Invalid tool result."]"#.into());
        if encoded.len() > MAX_TOOL_RESULT {
            r#"[false,"Tool result exceeds 1 MiB."]"#.into()
        } else {
            encoded
        }
    });
    let result = context.with(|ctx| {
        let run = || -> rquickjs::Result<String> {
            let runner: Function = ctx.eval(RUNNER)?;
            let invoke = Function::new(ctx.clone(), bridge)?;
            let promise: Promise = runner.call((code.trim(), catalog, invoke))?;
            promise.finish()
        };
        run().catch(&ctx).map_err(|e| {
            let details: String = e.to_string().chars().take(1024).collect();
            format!("Code Mode: {details}")
        })
    });
    if Instant::now() >= deadline.get() {
        return Err("Code Mode exceeded 2 seconds of JavaScript execution.".into());
    }
    let encoded = result?;
    if encoded.len() > MAX_RESULT {
        return Err("Code Mode output exceeds 64 KiB. Filter or summarize the result.".into());
    }
    serde_json::from_str(&encoded).map_err(|e| format!("Invalid Code Mode output: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_calls(_: &str, _: Value) -> Result<Value, String> {
        panic!("unexpected host call")
    }

    #[test]
    fn chains_tools_and_returns_only_the_final_value() {
        let tools = [
            json!({"name":"list", "description":"Read tasks"}),
            json!({"function":{"name":"by-id", "parameters":{"type":"object"}}}),
        ];
        let result = execute(
            r#"async () => {
                const open = (await codemode.list()).filter(t => !t.done);
                return await codemode["by-id"]({id: open[0].id});
            };"#,
            &tools,
            |name, args| match name {
                "list" => Ok(json!([{"id":1,"done":true},{"id":2,"done":false}])),
                "by-id" => Ok(json!({"found":args["id"]})),
                _ => unreachable!(),
            },
        );
        assert_eq!(result.unwrap(), json!({"found":2}));
    }

    #[test]
    fn search_and_describe_hide_host_metadata() {
        let tools = [json!({
            "name": "read",
            "description": "Task list",
            "inputSchema": {"type":"object"},
            "token": "secret"
        })];
        let result = execute(
            "const [t] = await codemode.search('task'); return codemode.describe(t.name)",
            &tools,
            no_calls,
        );
        assert_eq!(
            result.unwrap(),
            json!({"name":"read","description":"Task list","parameters":{"type":"object"}})
        );
    }

    #[test]
    fn isolates_globals_and_has_no_os_or_network_api() {
        execute("globalThis.x = 42;", &[], no_calls).unwrap();
        let result = execute(
            "return [typeof x, typeof process, typeof require, typeof fetch, typeof invoke]",
            &[],
            no_calls,
        );
        assert_eq!(result.unwrap(), json!(vec!["undefined"; 5]));
        assert!(execute("return import('os')", &[], no_calls).is_err());
    }

    #[test]
    fn enforces_the_allowlist_arguments_and_dispatcher_errors() {
        let tools = [json!({"name":"read"}), json!({"name":"code_mode"})];
        for code in [
            "return codemode.call('toString', {})",
            "return codemode.call('code_mode', {})",
            "return codemode.call('write', {})",
            "return codemode.read([])",
        ] {
            assert!(execute(code, &tools, no_calls).is_err());
        }
        let error = execute("return codemode.read()", &tools, |_, _| {
            Err("Approval denied".into())
        });
        assert!(error.unwrap_err().contains("Approval denied"));
    }

    #[test]
    fn limits_invocations_results_and_heap() {
        let tools = [json!({"name":"read"})];
        let result = execute("for (;;) await codemode.read()", &tools, |_, _| {
            Ok(Value::Null)
        });
        assert!(result.unwrap_err().contains("budget"));
        assert!(execute("return 'a'.repeat(65536)", &[], no_calls).is_err());
        assert!(execute("return new ArrayBuffer(64000000)", &[], no_calls).is_err());
    }

    #[test]
    fn interrupts_unbounded_execution_and_rejects_unresolved_promises() {
        assert!(execute("await new Promise(() => {})", &[], no_calls).is_err());
        let error = execute("while (true) {}", &[], no_calls).unwrap_err();
        assert!(error.contains("2 seconds"), "{error}");
    }
}
