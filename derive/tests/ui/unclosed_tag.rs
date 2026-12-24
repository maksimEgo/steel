use steel_template_derive::Template;

#[derive(Template)]
#[template(source = "<ul>
{% for item in items %}
</ul>")]
struct Page {}

fn main() {}
