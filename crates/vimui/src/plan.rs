//! The `:w` plan: the calls a write would make, shown before any is made, and how each is going. Pure.

/// How one of the plan's calls is going.
#[derive(Clone, Debug, PartialEq)]
pub enum OpState {
    Waiting,
    Running,
    Done,
    Failed(String),
}

/// The `:w` plan and how each call is going.
pub struct Plan<Op> {
    pub ops: Vec<(String, OpState)>,
    /// Calls that run in order, as indices into `ops`.
    pub chains: Vec<Vec<(usize, Op)>>,
    pub started: bool,
    /// The call the cursor is on.
    pub cursor: usize,
}

impl<Op> Plan<Op> {
    pub fn finished(&self) -> bool {
        self.ops.iter().all(|(_, s)| matches!(s, OpState::Done | OpState::Failed(_)))
    }
}

impl<Op> Plan<Op> {
    /// The plan for `chains` of calls, each of which runs in order. `describe` says what a call does, in a line.
    pub fn new(chains: Vec<Vec<Op>>, describe: impl Fn(&Op) -> String) -> Self {
        let mut ops = Vec::new();
        let mut number = |op: Op| {
            ops.push((describe(&op), OpState::Waiting));
            (ops.len() - 1, op)
        };
        let chains = chains.into_iter().map(|chain| chain.into_iter().map(&mut number).collect()).collect();
        Plan { ops, chains, started: false, cursor: 0 }
    }

    /// The call the cursor is on.
    pub fn at_cursor(&self) -> Option<&Op> {
        self.chains.iter().flatten().find(|(i, _)| *i == self.cursor).map(|(_, op)| op)
    }
}

impl<Op> Plan<Op> {
    /// How many calls were made, once every one of them worked.
    pub fn all_written(&self) -> Option<usize> {
        self.ops.iter().all(|(_, state)| *state == OpState::Done).then_some(self.ops.len())
    }
}

/// How one call of a chain being written is going.
pub enum Step<T> {
    Running,
    /// It was made: what it came to, or what went wrong.
    Finished(Result<T, String>),
    /// It wasn't made, since the call before it failed.
    Skipped,
}

impl OpState {
    /// What a call that was skipped shows as.
    pub fn skipped() -> OpState {
        OpState::Failed("skipped, since the step before it failed".into())
    }
}

/// Makes a chain's calls in order with `send`, telling `report` how each one goes, by its number in the
/// plan. A call that fails stops the chain, and the ones after it are skipped.
pub async fn write<Op: Clone, T, F: std::future::Future<Output = Result<T, String>>>(chain: Vec<(usize, Op)>, send: impl Fn(Op) -> F, report: impl Fn(usize, &Op, Step<T>)) {
    let mut failed = false;
    for (i, op) in &chain {
        if failed {
            report(*i, op, Step::Skipped);
            continue;
        }
        report(*i, op, Step::Running);
        let result = send(op.clone()).await;
        failed = result.is_err();
        report(*i, op, Step::Finished(result));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_are_numbered_across_chains_in_the_order_they_show() {
        let mut plan = Plan::new(vec![vec!["a", "b"], vec!["c"]], |op| op.to_uppercase());
        assert_eq!(plan.ops, [("A".into(), OpState::Waiting), ("B".into(), OpState::Waiting), ("C".into(), OpState::Waiting)]);
        assert_eq!(plan.chains, [vec![(0, "a"), (1, "b")], vec![(2, "c")]]);
        plan.cursor = 2;
        assert_eq!(plan.at_cursor(), Some(&"c"));
        assert!(!plan.finished());
        assert_eq!(plan.all_written(), None);
        plan.ops.iter_mut().for_each(|(_, state)| *state = OpState::Done);
        assert!(plan.finished());
        assert_eq!(plan.all_written(), Some(3));
    }
}
