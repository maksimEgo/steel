use steel_template_derive::Template;

#[derive(Template)]
#[template(source = "{% match state %}text{% when _ %}{% endmatch %}")]
struct Page {
    state: u8,
}

fn main() {}
