//! Only the bounded query reaches the store. Never log the prompt or keep it
//! in session state. Filtering reduces accidental disclosure but cannot
//! tell whether an ordinary word is private.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Start,
    Resume(Option<String>),
    Continue,
    Search(String),
    Quiet,
}

impl Action {
    pub fn prompt(text: &str) -> Self {
        let request = text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase();
        let request = request.trim_end_matches(['.', '!']);
        match request {
            "continue" | "keep going" => Self::Continue,
            "resume" => Self::Resume(None),
            _ => {
                let Some(words) = query(text) else {
                    return Self::Quiet;
                };
                if let Some(tag) = request.strip_prefix("resume ")
                    && task_tag(tag)
                    && words == request
                {
                    return Self::Resume(Some(tag.to_owned()));
                }
                Self::Search(words)
            }
        }
    }
}

pub(super) fn task_tag(tag: &str) -> bool {
    tag.strip_prefix("task-").is_some_and(|slug| {
        !slug.is_empty()
            && slug.len() <= 28
            && !slug.starts_with('-')
            && !slug.ends_with('-')
            && slug.bytes().all(|c| c.is_ascii_lowercase() || c == b'-')
    })
}

const STOP: &str =
    "a about after again all also am an and any are as at be been before being but by can
    could did do does doing done for from get got had has have having he her here him his
    how i if in into is it its just let lets like make me more most my need no not now of
    off on once only or other our out over please put same see she should so some such
    than that the their them then there these they this those through to too try under
    until up us use very want was we were what when where which while who why will with
    would you your yours ok okay yes thanks thank go run check look work";

fn query(text: &str) -> Option<String> {
    let mut words = Vec::new();
    let mut skip_value = false;
    for raw in text.split_whitespace() {
        let token = raw
            .trim_matches(|c| "\"'`.,;!?()[]{}<>".contains(c))
            .to_ascii_lowercase();
        let label = token.split(['=', ':']).next().unwrap_or_default();
        // Keep checking labels even after 24 words. A password can be a phrase.
        if matches!(
            label,
            "pass"
                | "password"
                | "passwd"
                | "passphrase"
                | "pwd"
                | "pw"
                | "mdp"
                | "motdepasse"
                | "secret"
                | "bearer"
                | "credential"
                | "credentials"
        ) {
            return None;
        }
        if words.len() >= 24 || token.is_empty() {
            continue;
        }
        if skip_value {
            skip_value = matches!(
                token.as_str(),
                "is" | "was" | "are" | "=" | ":" | "of" | "to" | "code"
            );
            continue;
        }
        if matches!(
            label,
            "token" | "key" | "apikey" | "api_key" | "auth" | "authorization" | "pin" | "otp"
        ) {
            skip_value = label == token.trim_end_matches([':', '=']);
            continue;
        }
        let token = token.strip_suffix(':').unwrap_or(&token);
        if token.len() > 40 || token.contains(['@', '=', ':', '/', '\\']) {
            continue;
        }
        let segments = token.split(|c: char| !c.is_ascii_alphanumeric() && !matches!(c, '_' | '-'));
        if segments.clone().any(|s| {
            s.len() >= 7
                && s.bytes().any(|b| b.is_ascii_digit())
                && s.bytes().any(|b| b.is_ascii_alphabetic())
        }) {
            continue;
        }
        for word in segments {
            let word = word.trim_matches(['-', '_']);
            if (3..=32).contains(&word.len())
                && word.as_bytes()[0].is_ascii_alphabetic()
                && !STOP.split_ascii_whitespace().any(|s| s == word)
                && !words.iter().any(|s| s == word)
                && words.len() < 24
            {
                words.push(word.to_owned());
            }
        }
    }
    (words.len() >= 2).then(|| words.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_deliberate_tagged_resume_clears_the_cache() {
        assert_eq!(
            Action::prompt(" RESUME  task-one! "),
            Action::Resume(Some("task-one".into()))
        );
        assert_eq!(Action::prompt("keep going."), Action::Continue);
        for text in [
            "resume task-a2b",
            "resume task-x extra",
            "resume task-something-",
            "resume task-private/a",
        ] {
            assert!(!matches!(Action::prompt(text), Action::Resume(_)));
        }
    }

    #[test]
    fn sensitive_labels_override_the_word_cap() {
        let long = (0..30)
            .map(|i| format!("word{i}"))
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(query(&long).unwrap().split_whitespace().count(), 24);
        for label in ["Bearer", "secret:", "password=two", "passphrase", "MDP"] {
            assert_eq!(
                Action::prompt(&format!("{long} {label} ordinary words")),
                Action::Quiet
            );
        }
        assert_eq!(
            query(
                "Look at widgets TOKEN is sentinel key=hidden a@b.com /private/test xxxxx=foo Error: 123abc456"
            ),
            Some("widgets error".into())
        );
    }
}
