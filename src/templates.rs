use minijinja::{AutoEscape, Environment};

fn add(env: &mut Environment<'static>, name: &'static str, source: &'static str) {
    env.add_template(name, source)
        .expect("embedded template must be valid");
}

pub fn environment() -> Environment<'static> {
    let mut env = Environment::new();
    add(
        &mut env,
        "base.html",
        include_str!("../templates/base.html"),
    );
    add(
        &mut env,
        "index.html",
        include_str!("../templates/index.html"),
    );
    add(
        &mut env,
        "widget_base.html",
        include_str!("../templates/widget_base.html"),
    );
    add(
        &mut env,
        "widget.html",
        include_str!("../templates/widget.html"),
    );
    add(
        &mut env,
        "widget.htmx",
        include_str!("../templates/widget.htmx"),
    );
    add(
        &mut env,
        "donations_page.html",
        include_str!("../templates/donations_page.html"),
    );
    add(
        &mut env,
        "donations.htmx",
        include_str!("../templates/donations.htmx"),
    );
    add(
        &mut env,
        "top_donators.htmx",
        include_str!("../templates/top_donators.htmx"),
    );
    add(
        &mut env,
        "admin/admin_base.html",
        include_str!("../templates/admin/admin_base.html"),
    );
    add(
        &mut env,
        "admin/index.html",
        include_str!("../templates/admin/index.html"),
    );
    add(
        &mut env,
        "admin/donation_create.html",
        include_str!("../templates/admin/donation_create.html"),
    );
    add(
        &mut env,
        "admin/donation_edit.html",
        include_str!("../templates/admin/donation_edit.html"),
    );
    add(
        &mut env,
        "admin/donations.html",
        include_str!("../templates/admin/donations.html"),
    );
    add(
        &mut env,
        "admin/widget_create.html",
        include_str!("../templates/admin/widget_create.html"),
    );
    add(
        &mut env,
        "admin/widget_edit.html",
        include_str!("../templates/admin/widget_edit.html"),
    );
    add(
        &mut env,
        "admin/widget_preview.html",
        include_str!("../templates/admin/widget_preview.html"),
    );
    add(
        &mut env,
        "admin/widget_preview_frame.html",
        include_str!("../templates/admin/widget_preview_frame.html"),
    );
    env.set_auto_escape_callback(|name| {
        if name.ends_with(".html") || name.ends_with(".htmx") {
            AutoEscape::Html
        } else {
            AutoEscape::None
        }
    });
    env
}
