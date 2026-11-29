#![forbid(unsafe_code)]

use {{engine_crate}}::process_task;

fn main() {
    let args = std::env::args().skip(1);
    let task = args.collect::<Vec<_>>().join(" ");
    if task == "--help" || task.is_empty() {
        println!("{} (level {})\nUsage: {{agent_id}} <task>", {{agent_package_literal}}, {{level}});
        return;
    }
    match process_task(&task) {
        Ok(result) => println!("{}", result.answer),
        Err(error) => {
            eprintln!("{}: {error}", {{agent_package_literal}});
            std::process::exit(2);
        }
    }
}
