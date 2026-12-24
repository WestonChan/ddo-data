use anyhow::{ensure, Result};

pub(crate) fn record_problem<Outcome>(problems: &mut Vec<String>, outcome: Result<Outcome>) -> Option<Outcome> {
    outcome.map_err(|error| problems.push(format!("{error:#}"))).ok()
}

pub(crate) fn record_owner_problems(problems: &mut Vec<String>, owner: &str, owner_problems: Vec<String>) {
    problems.extend(owner_problems.into_iter().map(|problem| format!("{owner}: {problem}")));
}

pub(crate) fn problem_message(problem_kind: &str, problems: &[String]) -> String {
    let messages = problems.join("\n");
    if problems.len() > 1 {
        format!("{} {problem_kind}:\n{messages}", problems.len())
    } else {
        messages
    }
}

pub(crate) fn reject_problems(problem_kind: &str, problems: &[String]) -> Result<()> {
    ensure!(problems.is_empty(), "{}", problem_message(problem_kind, problems));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::anyhow;

    #[test]
    fn an_owners_problems_each_name_the_owner() {
        let mut problems = vec!["other".to_string()];
        record_owner_problems(&mut problems, "owner", vec!["first".into(), "second".into()]);
        assert_eq!(problems, ["other", "owner: first", "owner: second"]);
    }

    #[test]
    fn every_recorded_problem_is_listed_and_one_problem_prints_alone() {
        let mut problems = Vec::new();
        assert_eq!(record_problem(&mut problems, Ok(7)), Some(7));
        reject_problems("problems", &problems).unwrap();
        assert_eq!(record_problem::<()>(&mut problems, Err(anyhow!("cause").context("first"))), None);
        assert_eq!(reject_problems("problems", &problems).unwrap_err().to_string(), "first: cause");
        record_problem::<()>(&mut problems, Err(anyhow!("second")));
        assert_eq!(
            reject_problems("problems", &problems).unwrap_err().to_string(),
            "2 problems:\nfirst: cause\nsecond"
        );
    }
}
