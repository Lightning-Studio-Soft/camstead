//! Every route a cloud router serves has its route in `template.yaml`
//! (an `HttpApi` event, method and path), and every route there is served by
//! a router: a route missing from the template answers API Gateway's own
//! `404 {"message":"Not Found"}` on the hosted cloud, while the local
//! server (and the journeys) serve it.
//!
//! The routers are read from the source of `cloud/crates` and
//! `cloud/functions`: each `Router::new(…)` chain, its `.get`, `.post`,
//! `.put`, `.patch`, `.delete` and `.route(Method::…, …)` calls, with paths
//! as string literals or `const` names. Any other form fails this test, so
//! a new one is taught here rather than skipped. `/_local/*` routes exist
//! only on the local server; axum's `Router::new()` (no state: fakes of
//! outside services) isn't the cloud's.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

type Routes = BTreeSet<(String, String)>;

fn cloud_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        if p.is_dir() {
            if name != "target" && name != "tests" {
                rust_files(&p, out);
            }
        } else if name.ends_with(".rs") {
            out.push(p);
        }
    }
}

/// The source without comments (string literals kept as they are).
fn strip_comments(src: &str) -> String {
    let b = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                let start = i;
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i += 1;
                out.push_str(&src[start..i.min(b.len())]);
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                    i += 1;
                }
                i += 2;
            }
            _ => {
                let c = src[i..].chars().next().unwrap_or(' ');
                out.push(c);
                i += c.len_utf8();
            }
        }
    }
    out
}

/// `const NAME: &str = "…";` anywhere in the scanned sources.
fn consts(sources: &[(PathBuf, String)]) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for (_, src) in sources {
        for line in src.lines() {
            let line = line
                .trim()
                .trim_start_matches("pub(crate) ")
                .trim_start_matches("pub ");
            let Some(rest) = line.strip_prefix("const ") else {
                continue;
            };
            let Some((name, rest)) = rest.split_once(':') else {
                continue;
            };
            let Some((ty, value)) = rest.split_once('=') else {
                continue;
            };
            let value = value.trim().trim_end_matches(';').trim();
            if ty.trim() == "&str" && value.starts_with('"') && value.ends_with('"') {
                out.insert(
                    name.trim().to_string(),
                    value[1..value.len() - 1].to_string(),
                );
            }
        }
    }
    out
}

/// The text inside the parentheses that open at `open` (exclusive) and the
/// index after the closing one.
fn group(src: &str, open: usize) -> (&str, usize) {
    let b = src.as_bytes();
    let (mut depth, mut i) = (0i32, open);
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return (&src[open + 1..i], i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    panic!("unbalanced parentheses");
}

/// The first argument, up to the first comma outside strings and brackets.
fn first_arg(args: &str) -> &str {
    let b = args.as_bytes();
    let (mut depth, mut i) = (0i32, 0);
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b',' if depth == 0 => return args[..i].trim(),
            _ => {}
        }
        i += 1;
    }
    args.trim()
}

fn path_of(arg: &str, consts: &HashMap<String, String>, at: &str) -> String {
    if arg.starts_with('"') && arg.ends_with('"') && arg.len() >= 2 {
        return arg[1..arg.len() - 1].to_string();
    }
    let name = arg.rsplit("::").next().unwrap_or(arg);
    consts.get(name).cloned().unwrap_or_else(|| {
        panic!("{at}: a route path this test can't read: `{arg}` (teach template_routes.rs)")
    })
}

/// Every route of every `Router::new(…)` chain in `src`.
fn routes_in(src: &str, file: &str, consts: &HashMap<String, String>, out: &mut Routes) {
    let mut from = 0;
    while let Some(found) = src[from..].find("Router::new(") {
        let start = from + found;
        let open = start + "Router::new".len();
        let (state, mut i) = group(src, open);
        // axum's `Router::new()` (fakes of outside services, the local
        // server's own routes) takes no state; the cloud's takes one.
        if state.trim().is_empty() {
            from = start + 1;
            continue;
        }
        let line = src[..start].lines().count();
        let at = format!("{file}:{line}");
        loop {
            let rest = &src[i..];
            let trimmed = rest.trim_start();
            let Some(call) = trimmed.strip_prefix('.') else {
                break;
            };
            let name: String = call
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            let open = i + (rest.len() - trimmed.len()) + 1 + name.len();
            if src.as_bytes().get(open) != Some(&b'(') {
                break;
            }
            let (args, next) = group(src, open);
            match name.as_str() {
                "get" | "post" | "put" | "patch" | "delete" => {
                    let path = path_of(first_arg(args), consts, &at);
                    out.insert((name.to_uppercase(), path));
                }
                "route" => {
                    let method = first_arg(args);
                    let method = method
                        .strip_prefix("Method::")
                        .or_else(|| method.strip_prefix("http::Method::"))
                        .unwrap_or_else(|| {
                            panic!("{at}: a route method this test can't read: `{method}`")
                        });
                    let path_arg = first_arg(args[args.find(',').unwrap_or(0) + 1..].trim());
                    out.insert((method.to_string(), path_of(path_arg, consts, &at)));
                }
                "limit" => {}
                // The chain is done: what follows uses the router.
                "into_service" | "dispatch" => break,
                other => panic!(
                    "{at}: a router call this test doesn't know: `.{other}(…)` (teach template_routes.rs)"
                ),
            }
            i = next;
        }
        from = start + 1;
    }
}

fn router_routes() -> Routes {
    let cloud = cloud_dir();
    let mut files = Vec::new();
    rust_files(&cloud.join("crates"), &mut files);
    rust_files(&cloud.join("functions"), &mut files);
    // The router's own unit tests build example routers.
    files.retain(|f| !f.ends_with("platform/src/router.rs"));
    let sources: Vec<(PathBuf, String)> = files
        .into_iter()
        .map(|f| {
            let src = std::fs::read_to_string(&f).unwrap();
            (f, strip_comments(&src))
        })
        .collect();
    let consts = consts(&sources);
    let mut out = Routes::new();
    for (file, src) in &sources {
        let name = file
            .strip_prefix(&cloud)
            .unwrap_or(file)
            .display()
            .to_string();
        routes_in(src, &name, &consts, &mut out);
    }
    out.retain(|(_, path)| !path.starts_with("/_local"));
    out
}

/// `{ Type: HttpApi, Properties: { …, Method: GET, Path: /v1/… } }` events.
fn template_routes() -> Routes {
    let raw = std::fs::read_to_string(cloud_dir().join("template.yaml")).unwrap();
    let mut out = Routes::new();
    for line in raw.lines().filter(|l| l.contains("Type: HttpApi")) {
        let field = |key: &str| -> String {
            let at = line
                .find(key)
                .unwrap_or_else(|| panic!("no {key} in: {line}"))
                + key.len();
            let value = line[at..].trim_start();
            // Paths with `{param}` are quoted.
            match value.strip_prefix('"') {
                Some(quoted) => quoted.split('"').next().unwrap_or_default().to_string(),
                None => value
                    .split([',', '}'])
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .to_string(),
            }
        };
        out.insert((field("Method:").to_uppercase(), field("Path:")));
    }
    out
}

#[test]
fn every_router_route_is_in_the_template_and_back() {
    let served = router_routes();
    let deployed = template_routes();
    assert!(
        served.len() > 40 && deployed.len() > 40,
        "read too little: {} served, {} in the template",
        served.len(),
        deployed.len()
    );
    let missing: Vec<_> = served.difference(&deployed).collect();
    let extra: Vec<_> = deployed.difference(&served).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "served but not in template.yaml (API Gateway answers 404): {missing:?}\nin template.yaml but served by no router: {extra:?}"
    );
}

#[test]
fn the_reader_sees_every_form() {
    let consts = HashMap::from([("P".to_string(), "/v1/p".to_string())]);
    let src = strip_comments(
        r#"
        Router::new(state)
            // .get("/v1/commented", h)
            .get("/v1/a", h)
            .post(
                "/v1/b/{id}",
                h,
            )
            .limit(4 * 1024)
            .put(P, h)
            .patch(crate::x::P, h)
            .route(Method::DELETE, "/v1/c", h)
            .into_service()
        "#,
    );
    let mut out = Routes::new();
    routes_in(&src, "t.rs", &consts, &mut out);
    let want: Routes = [
        ("GET", "/v1/a"),
        ("POST", "/v1/b/{id}"),
        ("PUT", "/v1/p"),
        ("PATCH", "/v1/p"),
        ("DELETE", "/v1/c"),
    ]
    .iter()
    .map(|(m, p)| (m.to_string(), p.to_string()))
    .collect();
    assert_eq!(out, want);
    let unknown = std::panic::catch_unwind(|| {
        routes_in(
            "Router::new(s).get(path_fn(), h)",
            "t.rs",
            &HashMap::new(),
            &mut Routes::new(),
        )
    });
    assert!(unknown.is_err(), "a path it can't read fails");
}
