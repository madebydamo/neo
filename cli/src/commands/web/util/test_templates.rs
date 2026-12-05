use rocket_dyn_templates::handlebars::Handlebars;
use std::path::Path;

/// Every `cli/templates/**/*.html.hbs` under the name Rocket gives it, so tests resolve partials.
pub fn handlebars() -> Handlebars<'static> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("templates");
    let mut hb = Handlebars::new();
    register_dir(&mut hb, &root, &root);
    hb
}

fn register_dir(hb: &mut Handlebars<'static>, root: &Path, dir: &Path) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            register_dir(hb, root, &path);
            continue;
        }
        let rel = path.strip_prefix(root).unwrap().to_string_lossy();
        if let Some(name) = rel.strip_suffix(".html.hbs") {
            let src = std::fs::read_to_string(&path).unwrap();
            hb.register_template_string(name, src).unwrap();
        }
    }
}
