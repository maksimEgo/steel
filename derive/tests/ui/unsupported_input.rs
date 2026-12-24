use steel_template_derive::Template;

#[derive(Template)]
#[template(source = "text")]
enum Page {
    A,
}

#[derive(Template)]
#[template(source = "text", mode = "html")]
struct Options {}

fn main() {}
