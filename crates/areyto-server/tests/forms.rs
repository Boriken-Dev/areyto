//! Forms from schemas: a provider's settings, a library, a source.

mod support;

use support::Lab;

#[test]
fn a_providers_settings_form_comes_from_its_schema() {
    let lab = Lab::empty("forms");
    let answer = lab.get("/api/v1/providers/areyto_source_fs/form");
    assert_eq!(answer.status, 200, "{}", answer.text());
    let body = answer.json();
    assert!(body["form"].is_object(), "{body}");
    assert_eq!(
        body["layout"][0]["fields"],
        serde_json::json!(["root", "page"]),
        "{body}"
    );
    assert!(body["schema"]["properties"]["root"].is_object(), "{body}");
    let none = lab.get("/api/v1/providers/areyto_content_pcap/form").json();
    assert!(
        none["form"].is_null(),
        "a provider taking no settings has no form: {none}"
    );
    assert_eq!(lab.get("/api/v1/providers/areyto_nothing/form").status, 404);
}

#[test]
fn a_librarys_form_names_its_fields() {
    let lab = Lab::empty("library-form");
    let answer = lab.get("/api/v1/forms/library");
    assert_eq!(answer.status, 200, "{}", answer.text());
    let body = answer.json();
    let fields: Vec<String> = body["layout"]
        .as_array()
        .expect("groups")
        .iter()
        .flat_map(|g| g["fields"].as_array().cloned().unwrap_or_default())
        .filter_map(|f| f.as_str().map(str::to_string))
        .collect();
    for field in ["sources", "content_types", "metadata"] {
        assert!(fields.iter().any(|f| f == field), "{field} in {body}");
    }
    assert_eq!(lab.get("/api/v1/forms/source").status, 200);
    assert_eq!(lab.get("/api/v1/forms/nothing").status, 404);
}
