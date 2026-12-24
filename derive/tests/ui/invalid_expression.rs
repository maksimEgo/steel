use steel_template_derive::Template;

#[derive(Template)]
#[template(source = "<h1>
{{ user.name( }}
</h1>")]
struct Page {}

fn main() {}
