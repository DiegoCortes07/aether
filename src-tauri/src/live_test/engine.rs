use std::fmt;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Outcome {
    Pending,
    Running,
    Passed,
    Captured(String),
    KeySent,
    Failed(String),
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pending => f.write_str("Pending"),
            Self::Running => f.write_str("Running"),
            Self::Passed => f.write_str("Passed"),
            Self::Captured(name) => write!(f, "Captura: {name}"),
            Self::KeySent => f.write_str("Key sent"),
            Self::Failed(reason) => write!(f, "Failed: {reason}"),
        }
    }
}

pub(super) fn run<T>(
    steps: &[T],
    mut attempt: impl FnMut(&T) -> Outcome,
    mut record: impl FnMut(usize, Outcome),
) {
    for (index, step) in steps.iter().enumerate() {
        record(index, Outcome::Running);
        record(index, attempt(step));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_order_and_records_each_failure_without_calling_key_sent_a_pass() {
        let attempted = std::cell::RefCell::new(Vec::new());
        let mut events = Vec::new();
        run(
            &[0, 1, 2, 3],
            |&step| {
                attempted.borrow_mut().push(step);
                match step {
                    0 => Outcome::Failed("text not observed".into()),
                    1 => Outcome::KeySent,
                    _ => Outcome::Failed("target unavailable".into()),
                }
            },
            |index, state| events.push((index, state)),
        );

        assert_eq!(*attempted.borrow(), vec![0, 1, 2, 3]);
        assert_eq!(
            events,
            vec![
                (0, Outcome::Running),
                (0, Outcome::Failed("text not observed".into())),
                (1, Outcome::Running),
                (1, Outcome::KeySent),
                (2, Outcome::Running),
                (2, Outcome::Failed("target unavailable".into())),
                (3, Outcome::Running),
                (3, Outcome::Failed("target unavailable".into())),
            ]
        );
    }
}
