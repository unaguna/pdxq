use super::output::{to_json_value, to_pdx, to_raw};
use super::*;

const SRC: &str = "\
# header
@C = 1
focus_tree = {
\tid = GER_tree
\tfocus = {
\t\tid = GER_a
\t\tcost = 10
\t\tavailable = {
\t\t\tdate > 1939.1.1
\t\t\t# keep me
\t\t\thas_country_flag = \"quoted flag\"
\t\t}
\t}
\tfocus = { id = GER_b cost = -.15 } # dup
\tfocus = { id = GER_c cost = @C }
\tcolor = rgb { 168 28 35 }
\tcountries = { GER ITA }
}
";

fn query(q: &str) -> Vec<Val> {
    let parsed = crate::parse_str(SRC).unwrap();
    let input = input_of(parsed, Some("f.txt".into()));
    let q = Query::parse(q).unwrap_or_else(|e| panic!("{}", e.render(q)));
    q.run(&input, &Env::default()).unwrap()
}

/// Outputs in `-r` form, joined by `|`.
fn raw(q: &str) -> String {
    query(q).iter().map(to_raw).collect::<Vec<_>>().join("|")
}

fn pdx(q: &str) -> String {
    query(q).iter().map(to_pdx).collect::<Vec<_>>().join("|")
}

fn run_err(q: &str) -> String {
    let parsed = crate::parse_str(SRC).unwrap();
    let input = input_of(parsed, None);
    Query::parse(q)
        .unwrap()
        .run(&input, &Env::default())
        .unwrap_err()
        .message()
}

#[test]
fn duplicate_keys_are_all_returned() {
    assert_eq!(raw(".focus_tree.focus.id"), "GER_a|GER_b|GER_c");
    assert_eq!(raw(".focus_tree.focus[1].id"), "GER_b");
    assert_eq!(raw(".focus_tree.focus[-1].id"), "GER_c");
    assert_eq!(raw(".focus_tree.focus[5].id"), "");
    assert_eq!(raw("..id"), "GER_tree|GER_a|GER_b|GER_c");
    assert_eq!(raw("..focus[0].id"), "GER_a");
    assert_eq!(raw(".missing"), "");
    // Scalar entries have no children: no error.
    assert_eq!(raw("..id | .x"), "");
}

#[test]
fn entries_and_operators() {
    assert_eq!(pdx("..date"), "date > 1939.1.1");
    assert_eq!(raw("..date | op"), ">");
    assert_eq!(raw("..date | select(op == \">\") | value"), "1939.1.1");
    assert_eq!(raw("..date | select(. > 1938.12.31) | key"), "date");
    assert_eq!(raw("..date | select(. > 1939.1.1)"), "");
    assert_eq!(raw("..has_country_flag | quoted"), "true");
    assert_eq!(raw("..color | tag"), "rgb");
    assert_eq!(raw("..color[]"), "168|28|35");
    assert_eq!(raw(".focus_tree.countries | .[]"), "GER|ITA");
    assert_eq!(raw(".focus_tree.countries.[1]"), "ITA");
    assert_eq!(raw("..focus | line"), "5|14|15");
    assert_eq!(raw("..date | file"), "f.txt");
    assert_eq!(raw("..date | parent | parent | .id"), "GER_a");
    assert_eq!(
        raw(".focus_tree | keys | join(\",\")"),
        "id,focus,focus,focus,color,countries"
    );
    assert_eq!(raw("..focus | has(\"available\")"), "true|false|false");
}

#[test]
fn comparisons_on_scalars() {
    assert_eq!(raw("..focus | select(.cost >= 10) | .id"), "GER_a");
    assert_eq!(raw("..focus | select(.cost < 0) | .id"), "GER_b");
    // A constant is neither greater nor less than a number.
    assert_eq!(raw("..focus | select(.cost < 100) | .id"), "GER_a|GER_b");
    assert_eq!(raw("..focus | select(.cost == \"@C\") | .id"), "GER_c");
    assert_eq!(raw(".focus_tree.focus[0].cost * 2"), "20");
    assert_eq!(raw("[..cost | tonumber?] | add"), "9.85");
    assert_eq!(
        raw("..id | select(test(\"^ger_[ab]$\"; \"i\"))"),
        "GER_a|GER_b"
    );
    assert_eq!(
        raw("..id | select(startswith(\"GER_\") and endswith(\"c\"))"),
        "GER_c"
    );
}

#[test]
fn language_features() {
    assert_eq!(raw("count(..focus)"), "3");
    assert_eq!(raw("first(..focus.id)"), "GER_a");
    assert_eq!(raw("[..focus.id] | length"), "3");
    assert_eq!(raw("[..focus.id] | map(ascii_downcase) | .[0]"), "ger_a");
    assert_eq!(
        raw("..focus | \"\\(.id)=\\(.cost)\""),
        "GER_a=10|GER_b=-.15|GER_c=@C"
    );
    assert_eq!(
        raw("..focus as $f | $f.id | select(. == \"GER_b\")"),
        "GER_b"
    );
    assert_eq!(raw("reduce (..cost | tonumber?) as $c (0; . + $c)"), "9.85");
    assert_eq!(
        raw("if count(..focus) > 2 then \"many\" else \"few\" end"),
        "many"
    );
    assert_eq!(raw(".nothing // \"default\""), "default");
    assert_eq!(raw("try error(\"x\") catch ."), "x");
    assert_eq!(raw("[3, 1, 2] | sort | .[0]"), "1");
    assert_eq!(raw("[..focus] | sort_by(.id) | .[-1].id"), "GER_c");
    assert_eq!(raw("[..focus | .cost] | group_by(type) | length"), "1");
    assert_eq!(raw("limit(2; ..focus.id)"), "GER_a|GER_b");
    assert_eq!(raw(".focus_tree.focus[0].cost == 10.000"), "true");
    assert_eq!(raw("\"yes\" == true"), "true");
}

/// Used to panic: dates and other strings were treated as equal.
#[test]
fn sorting_dates_with_other_strings() {
    assert_eq!(
        raw(r#"["b", "1939.1.1", "a", 5, "1936.10.1", "1936.2.1", "0x"] | sort | join(" ")"#),
        "5 1936.2.1 1936.10.1 1939.1.1 0x a b"
    );
    // Rust's sort only detects an inconsistent order in longer lists.
    let src: Vec<String> = (0..200)
        .map(|i| match i % 3 {
            0 => format!("{}.1.1", 1900 + i * 37 % 100),
            1 => format!("w{}", i * 53 % 200),
            _ => format!("{}x", i * 71 % 200),
        })
        .collect();
    let input = input_of(crate::parse_str(&src.join(" ")).unwrap(), None);
    for q in [
        "[.[]] | sort | length",
        "[.[]] | group_by(.) | map(length) | add",
    ] {
        let out = Query::parse(q).unwrap().run(&input, &Env::default());
        assert_eq!(to_raw(&out.unwrap()[0]), "200", "{q}");
    }
}

/// Used to overflow the stack.
#[test]
fn comparing_equal_nulls_and_booleans() {
    assert_eq!(
        raw(r#"[true, null, 1, false, null, true, false] | sort | map(tostring) | join(" ")"#),
        "null null false false true true 1"
    );
    // Every item has the same key.
    assert_eq!(raw("[1, 2, 3] | group_by(null) | length"), "1");
    assert_eq!(raw("[2, 1] | sort_by(true) | .[0]"), "2");
    assert_eq!(raw("[null, null] | unique | length"), "1");
    assert_eq!(raw("[null, null] | min == null"), "true");
    assert_eq!(raw("null <= null and true >= true"), "true");
    assert_eq!(raw("null < null or false < false"), "false");
}

#[test]
fn pdx_output_keeps_comments_and_reindents() {
    assert_eq!(
        pdx(".focus_tree.focus[0].available"),
        "available = {\n\tdate > 1939.1.1\n\t# keep me\n\thas_country_flag = \"quoted flag\"\n}"
    );
    assert_eq!(
        pdx(".focus_tree.focus[1]"),
        "focus = { id = GER_b cost = -.15 }"
    );
    assert_eq!(
        pdx(".focus_tree.focus[1] | value"),
        "{ id = GER_b cost = -.15 }"
    );
    assert_eq!(pdx("[..focus.id | value]"), "{ GER_a GER_b GER_c }");
    assert_eq!(pdx("[..focus[1].id]"), "{\n\tid = GER_b\n}");
    assert_eq!(pdx("\"a b\""), "\"a b\"");
    assert_eq!(pdx(".focus_tree.color"), "color = rgb { 168 28 35 }");
}

#[test]
fn json_output() {
    let v = query(".focus_tree.focus[1]");
    assert_eq!(
        to_json_value(&v[0], false),
        serde_json::json!({"key": "focus", "op": "=", "value": [
            {"key": "id", "op": "=", "value": "GER_b"},
            {"key": "cost", "op": "=", "value": "-.15"}
        ]})
    );
    let v = query("..date");
    assert_eq!(
        to_json_value(&v[0], true),
        serde_json::json!({"key": "date", "op": ">", "value": "1939.1.1", "line": 9, "path": "f.txt"})
    );
    let v = query("[1, 0.5, \"x\", null]");
    assert_eq!(
        to_json_value(&v[0], false),
        serde_json::json!([1, 0.5, "x", null])
    );
}

#[test]
fn runtime_errors() {
    assert!(run_err("..date | value | .x").contains("cannot get .x"));
    assert!(run_err("1 | .x").contains("cannot get .x"));
    assert!(run_err("..id | .[]").contains("cannot iterate"));
    assert!(run_err("..focus[0].id * 2").contains("cannot multiply"));
}

#[test]
fn syntax_error_rendering() {
    let e = Query::parse(".a |").unwrap_err();
    assert_eq!(
        e.render(".a |"),
        "unexpected end of query\n    .a |\n        ^"
    );
}

#[test]
fn unknown_function_is_a_parse_error() {
    let e = Query::parse("..focus | if false then nosuch else . end").unwrap_err();
    assert_eq!(e.message, "nosuch/0 is not defined");
    assert_eq!(e.pos, Some(24));
}

/// Every pair in the parser's table must be handled by `call`.
#[test]
fn builtin_table_matches_call() {
    let parsed = crate::parse_str(SRC).unwrap();
    let input = input_of(parsed, None);
    for &(name, arity) in eval::BUILTINS {
        let args = vec![". "; arity].join("; ");
        let q = if arity == 0 {
            name.to_string()
        } else {
            format!("{name}({args})")
        };
        let q = Query::parse(&q).unwrap();
        if let Err(e) = q.run(&input, &Env::default()) {
            assert!(
                !e.message().contains("is not defined"),
                "{name}/{arity}: {}",
                e.message()
            );
        }
    }
}

/// Every `("name", n)` arm of `call` must be in the parser's table, or the
/// parser would reject a function that exists.
#[test]
fn call_arms_are_in_builtin_table() {
    let src = include_str!("eval.rs");
    let body = src.split("fn call(").nth(1).unwrap();
    let body = body.split("\nfn ").next().unwrap();
    for arm in body.split("(\"").skip(1) {
        let Some((name, rest)) = arm.split_once("\", ") else {
            continue;
        };
        let Some(arity) = rest.split(')').next().and_then(|n| n.parse().ok()) else {
            continue;
        };
        assert!(
            eval::BUILTINS.contains(&(name, arity)),
            "{name}/{arity} is handled by call but missing from BUILTINS"
        );
    }
}

/// Outputs as compact JSON, joined by `|`.
fn json(q: &str) -> String {
    query(q)
        .iter()
        .map(|v| to_json_value(v, false).to_string())
        .collect::<Vec<_>>()
        .join("|")
}

#[test]
fn objects() {
    // Entries are written as their value, numbers as numbers, and a missing
    // key as null.
    assert_eq!(
        json("..focus | {id, c: .cost, a: .available | count(.[])}"),
        r#"{"id":"GER_a","c":10,"a":2}|{"id":"GER_b","c":-0.15,"a":null}|{"id":"GER_c","c":"@C","a":null}"#
    );
    assert_eq!(json("{x: .nothing}"), r#"{"x":null}"#);
    assert_eq!(
        json("{t: .focus_tree.countries}"),
        r#"{"t":[{"value":"GER"},{"value":"ITA"}]}"#
    );
    assert_eq!(
        json("{ids: [..focus.id]}"),
        r#"{"ids":["GER_a","GER_b","GER_c"]}"#
    );
    // Only unquoted numbers without leading zeros become JSON numbers.
    let input = input_of(
        crate::parse_str("a = 007 b = \"1\" c = 1.50 d = 123456789012345678901234567890").unwrap(),
        None,
    );
    let out = Query::parse("{a, b, c, d}")
        .unwrap()
        .run(&input, &Env::default());
    assert_eq!(
        to_json_value(&out.unwrap()[0], false).to_string(),
        r#"{"a":"007","b":"1","c":1.5,"d":"123456789012345678901234567890"}"#
    );
    // Keys and combinations.
    assert_eq!(
        json(r#"1 as $x | {$x, "a b": 2, ("k" + "1"): 3, "n\($x)": 4}"#),
        r#"{"x":1,"a b":2,"k1":3,"n1":4}"#
    );
    assert_eq!(
        json("{a: (1, 2), b: (3, 4)}"),
        r#"{"a":1,"b":3}|{"a":1,"b":4}|{"a":2,"b":3}|{"a":2,"b":4}"#
    );
    assert_eq!(json("{a: 1, a: 2}"), r#"{"a":2}"#);
    assert_eq!(json(r#"{"id"}"#), r#"{"id":null}"#);
    assert!(run_err("{(1): 2}").contains("object key"));
    // The entry itself is still there.
    assert_eq!(raw("{d: ..date} | .d | op"), ">");
}

#[test]
fn using_objects() {
    assert_eq!(raw("{a: 1, b: {c: 2}} | .a, .b.c, .nothing"), "1|2");
    assert_eq!(raw("{a: [7, 8]} | .a[1], .a.[0], .[\"a\"][-1]"), "8|7|8");
    assert_eq!(raw("{a: {b: 5}} | .a[\"b\"]"), "5");
    assert_eq!(raw("{b: 1, a: 2} | .[]"), "1|2");
    assert_eq!(raw("{b: 1, a: 2} | keys | join(\",\")"), "b,a");
    assert_eq!(
        raw("{a: 1} | has(\"a\"), has(\"b\"), length, type"),
        "true|false|1|object"
    );
    assert_eq!(raw("{a: {id: 3}} | ..id"), "3");
    assert_eq!(json("{b: 1, a: 2} + {b: 3}"), r#"{"b":3,"a":2}"#);
    assert_eq!(
        raw("{a: 1, b: 2} == {b: 2, a: 1}, {a: 1} == {a: 2}"),
        "true|false"
    );
    assert_eq!(
        raw("{a: 1, b: 0} < {a: 0, c: 0}, {a: 2} < {b: 1}, {a: 1} < {a: 2}"),
        "true|true|true"
    );
    assert_eq!(
        json("[..focus | {id}] | sort_by(.id) | last"),
        r#"{"id":"GER_c"}"#
    );
    assert_eq!(
        pdx("..focus[0] | {id, \"a b\": \"x y\", n: null, f: .available}"),
        "{\n\tid = GER_a\n\t\"a b\" = \"x y\"\n\tn = null\n\tf = {\n\t\tdate > 1939.1.1\n\t\t# keep me\n\t\thas_country_flag = \"quoted flag\"\n\t}\n}"
    );
}

#[test]
fn table_rows() {
    assert_eq!(
        raw("..focus | [.id, .cost] | @csv"),
        "\"GER_a\",10|\"GER_b\",-.15|\"GER_c\",\"@C\""
    );
    assert_eq!(raw("..focus[0] | {id, x: .x, cost} | @tsv"), "GER_a\t\t10");
    assert_eq!(raw("..countries | @tsv"), "GER\tITA");
    assert_eq!(
        raw(r#"["a\tb\\c\nd", null, true, 1.5, "say \"x\", y"] | @tsv, @csv"#),
        "a\\tb\\\\c\\nd\t\ttrue\t1.5\tsay \"x\", y|\"a\tb\\c\nd\",,true,1.5,\"say \"\"x\"\", y\""
    );
    assert!(run_err("[[1]] | @csv").contains("array cannot be a cell"));
    assert!(run_err("1 | @tsv").contains("expected an array"));
}

#[test]
fn regex_functions() {
    assert_eq!(raw(r#"..focus[0].id | sub("^GER_"; "PRU_")"#), "PRU_a");
    assert_eq!(
        raw(r#""a_b_c" | sub("_"; " "), gsub("_"; " ")"#),
        "a b_c|a b c"
    );
    assert_eq!(
        raw(r#""a_b_c" | sub("_"; ""; "g"), gsub("B"; "x"; "i")"#),
        "abc|a_x_c"
    );
    assert_eq!(raw(r#""abc" | sub("x"; "y")"#), "abc");
    assert_eq!(
        raw(r#""GER_x" | sub("(?<t>[A-Z]+)_"; "\(.t | ascii_downcase)-")"#),
        "ger-x"
    );
    // Same results as jq 1.7.
    assert_eq!(raw(r#""pp" | gsub("p"; "a", "b")"#), "aa|bb");
    assert_eq!(raw(r#""ab" | gsub(""; "-"), gsub("^"; "x")"#), "-a-b-|xab");
    assert_eq!(raw(r#""日本語" | gsub("本"; "-")"#), "日-語");
    assert_eq!(
        json(r#"..focus.id | capture("^(?<tag>[A-Z]{3})_(?<name>[ab])(?<z>z)?$")"#),
        r#"{"tag":"GER","name":"a","z":null}|{"tag":"GER","name":"b","z":null}"#
    );
    assert_eq!(
        json(r#""ab" | capture("(?<l>.)"; "g")"#),
        r#"{"l":"a"}|{"l":"b"}"#
    );
    assert_eq!(raw(r#""a, b,c" | splits(", *")"#), "a|b|c");
    assert_eq!(raw(r#""aXbxc" | splits("x"; "i")"#), "a|b|c");
    assert_eq!(raw(r#"["" | splits("a")] | length"#), "1");
    assert!(run_err(r#""a" | sub("("; "")"#).contains("sub: invalid regex"));
    assert!(run_err(r#""a" | gsub("a"; 1)"#).contains("expected a string"));
    assert!(run_err(r#"1 | splits("a")"#).contains("expected a string"));
}
