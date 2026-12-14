/// Every maintenance step inside the `site_admin` block is also named in
/// the condition that enters it.
///
/// The bug this exists for, measured on eqldb-dev on 8 Sep 2026:
/// `--stand-down` was parsed, was handled, and was not in the
/// `site_admin` roster. The flag therefore fell all the way through to
/// the server, which bound a port and started answering requests. No
/// error, no message, no withdrawal --- a command that says nothing and
/// serves the site instead is the worst shape a no-op can take, because
/// the operator's next move is to run the *other* half of the withdrawal
/// and believe the pair is done.
///
/// Checked against the source rather than a list kept beside it, for the
/// same reason `every_editor_gated_page_is_linked_from_the_dashboard`
/// is: the tenth flag is added by somebody who has never read this file.
#[test]
fn every_step_in_the_site_admin_block_is_in_the_roster() {
    let src: &str = &crate::source_text::whole();

    // The roster: the expression `let site_admin = ...;`.
    let at = src.find("let site_admin =").expect("the site_admin roster");
    let roster = &src[at..at + src[at..].find(';').expect("its semicolon")];

    // The block enters `cli::site_admin`, whose body is the steps (EQLDB-204
    // moved them out of `run`). Both halves are checked: the block has to
    // hand over, and the steps are read from the function it hands to.
    let block = src
        .find("\n    if site_admin {")
        .expect("the site_admin block");
    assert!(
        src[block..block + 120].contains("cli::site_admin("),
        "the site_admin block no longer hands over to cli::site_admin"
    );
    let open = src.find("\nfn site_admin(").expect("cli::site_admin");
    let body = {
        let from = open + src[open..].find('{').unwrap();
        let mut depth = 0usize;
        let mut end = from;
        for (i, c) in src[from..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = from + i;
                        break;
                    }
                }
                _ => {}
            }
        }
        &src[from..end]
    };

    // Top level of the function only --- four spaces of indent. A guard
    // nested inside one of these steps is part of that step, not a step.
    let mut steps: Vec<String> = Vec::new();
    for line in body.lines() {
        let Some(rest) = line.strip_prefix("    if ") else {
            continue;
        };
        // `if let Some(x) = flag...` and `if flag {` are both a step.
        let subject = match rest.strip_prefix("let Some(") {
            Some(r) => match r.split_once("= ") {
                Some((_, s)) => s,
                None => continue,
            },
            None => rest,
        };
        let name: String = subject
            .chars()
            .take_while(|c| c.is_ascii_lowercase() || *c == '_')
            .collect();
        if name.is_empty() {
            continue;
        }
        // A flag, not a local: it is declared `let mut NAME` up in the
        // argument parsing. `db` and the rest fail this because they are
        // not bare identifiers in a guard, but say it out loud anyway.
        if !src.contains(&format!("let mut {name}")) {
            continue;
        }
        steps.push(name);
    }

    assert!(
        steps.len() >= 4,
        "found only {} steps: {steps:?}",
        steps.len()
    );
    for step in &steps {
        assert!(
            roster.contains(step.as_str()),
            "`{step}` is handled inside the site_admin block and is not in the \
                 condition that enters it, so `--{}` falls through to the server \
                 and silently does nothing.\nroster: {roster}",
            step.replace('_', "-")
        );
    }
}
