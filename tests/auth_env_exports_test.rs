use std::path::Path;

fn exports(toml: &str) -> Vec<(String, String)> {
    forgedb::config::parse_config(toml, Path::new("forgedb.toml"))
        .unwrap_or_else(|e| panic!("config does not parse: {e}\n{toml}"))
        .auth
        .env_exports()
}

fn value<'a>(exports: &'a [(String, String)], name: &str) -> Option<&'a str> {
    exports.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

#[test]
fn allow_missing_issuer_and_audience_reach_the_server_environment() {
    let out = exports(
        "[auth]\nenabled = true\nissuer = \"https://idp.example\"\naudience = \"api\"\n\
         allow_missing_issuer = true\nallow_missing_audience = false\n",
    );
    assert_eq!(value(&out, "FORGEDB_JWT_ALLOW_MISSING_ISSUER"), Some("true"));
    assert_eq!(value(&out, "FORGEDB_JWT_ALLOW_MISSING_AUDIENCE"), Some("false"));
}

#[test]
fn unset_allow_missing_switches_export_nothing_so_the_server_rejects_by_default() {
    let out = exports("[auth]\nenabled = true\nissuer = \"https://idp.example\"\naudience = \"api\"\n");
    assert_eq!(value(&out, "FORGEDB_JWT_ALLOW_MISSING_ISSUER"), None);
    assert_eq!(value(&out, "FORGEDB_JWT_ALLOW_MISSING_AUDIENCE"), None);
}
