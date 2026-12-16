use forgedb_codegen::{OpenApiGenerator, TypeScriptGenerator};
use forgedb_parser::Parser;

const SCHEMA: &str = r#"
Vendor {
  id: string(4!)
  name: string
}

Ledger {
  ref_id: +uuid
  note: string
  at: +timestamp
  seq: u64
}

Reading {
  id: +u64
  value: f64
  taken_at: +timestamp
  memo: string?
}
"#;

fn parse(src: &str) -> forgedb_parser::Schema {
    Parser::new(src)
        .and_then(|mut p| p.parse())
        .unwrap_or_else(|e| panic!("fixture schema must parse: {e}\n{src}"))
}

fn create_statement(ts: &str, model: &str) -> String {
    let head = format!("export type {model}Create ");
    let start = ts
        .find(&head)
        .unwrap_or_else(|| panic!("no `{head}` declaration in the generated SDK"));
    let len = ts[start..]
        .find(';')
        .unwrap_or_else(|| panic!("the `{head}` declaration is not terminated"));
    ts[start..=start + len]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

// REGRESSION(#259): the TS create type omits exactly the server-synthesized fields, not the literal name `id`.
#[test]
fn the_typescript_create_type_omits_exactly_the_server_synthesized_fields() {
    let ts = TypeScriptGenerator::generate(&parse(SCHEMA)).unwrap().code;
    assert_eq!(
        create_statement(&ts, "Vendor"),
        "export type VendorCreate = Vendor;",
        "a client-supplied `id` is required by the handler, so the create type must keep it"
    );
    assert_eq!(
        create_statement(&ts, "Ledger"),
        "export type LedgerCreate = Omit<Ledger, 'ref_id' | 'at'>;",
        "a `+uuid` identity not named `id` and a `+timestamp` are both filled in by the server"
    );
    assert_eq!(
        create_statement(&ts, "Reading"),
        "export type ReadingCreate = Omit<Reading, 'id' | 'taken_at'>;",
        "an integer identity and a `+timestamp` are both filled in by the server"
    );
}

// REGRESSION(#259): openapi.json documents a create body whose `required` leaves out server-synthesized fields.
#[test]
fn the_openapi_create_body_requires_only_what_the_handler_requires() {
    let spec: serde_json::Value =
        serde_json::from_str(&OpenApiGenerator::generate(&parse(SCHEMA)).unwrap().code).unwrap();
    let schemas = &spec["components"]["schemas"];
    let cases: &[(&str, &str, &[&str], &[&str])] = &[
        ("Vendor", "/api/vendor", &["id", "name"], &[]),
        ("Ledger", "/api/ledger", &["note", "seq"], &["ref_id", "at"]),
        ("Reading", "/api/reading", &["value"], &["id", "taken_at"]),
    ];
    for (model, path, required, synthesized) in cases {
        let create = format!("{model}Create");
        assert_eq!(
            spec["paths"][*path]["post"]["requestBody"]["content"]["application/json"]["schema"]
                ["$ref"],
            format!("#/components/schemas/{create}"),
            "POST {path} must document the create schema, not the response model"
        );
        let body = &schemas[&create];
        let got: Vec<&str> = body["required"]
            .as_array()
            .unwrap_or_else(|| panic!("{create} has no `required`"))
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert_eq!(&got, required, "{create}.required");
        for f in *synthesized {
            assert!(
                body["properties"].get(*f).is_none(),
                "{create} must not document the server-filled `{f}`"
            );
        }
        assert!(
            schemas[*model]["properties"]["id"].is_object()
                || schemas[*model]["properties"]["ref_id"].is_object(),
            "the response schema {model} keeps its identity"
        );
    }
    assert_eq!(
        spec["paths"]["/api/vendor/{id}"]["put"]["requestBody"]["content"]["application/json"]
            ["schema"]["$ref"],
        "#/components/schemas/Vendor",
        "PUT still takes the whole record"
    );
}
