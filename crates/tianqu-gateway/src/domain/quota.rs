#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct TokenAccount {
    pub(crate) balance: i64,
    pub(crate) reserved: i64,
}

impl TokenAccount {
    pub(crate) fn available(self) -> Option<i64> {
        self.balance.checked_sub(self.reserved)
    }

    pub(crate) fn can_reserve(self, amount: i64) -> bool {
        amount > 0
            && self.reserved >= 0
            && self
                .available()
                .and_then(|available| available.checked_sub(amount))
                .is_some_and(|remaining| remaining >= 0)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct TokenUsage {
    pub(crate) input: Option<i64>,
    pub(crate) output: Option<i64>,
    pub(crate) cache_creation_input: Option<i64>,
    pub(crate) cache_read_input: Option<i64>,
}

impl TokenUsage {
    /// Only confirmed fields contribute. Missing output or cache usage is never
    /// converted to zero and remains visible in the persisted usage record.
    pub(crate) fn confirmed_total(self) -> Option<i64> {
        let mut total = 0_i64;
        let mut present = false;
        for value in [
            self.input,
            self.output,
            self.cache_creation_input,
            self.cache_read_input,
        ]
        .into_iter()
        .flatten()
        {
            if value < 0 {
                return None;
            }
            total = total.checked_add(value)?;
            present = true;
        }
        present.then_some(total)
    }

    pub(crate) fn merge(&mut self, newer: Self) {
        merge_field(&mut self.input, newer.input);
        merge_field(&mut self.output, newer.output);
        merge_field(&mut self.cache_creation_input, newer.cache_creation_input);
        merge_field(&mut self.cache_read_input, newer.cache_read_input);
    }
}

fn merge_field(target: &mut Option<i64>, newer: Option<i64>) {
    if newer.is_some() {
        *target = newer;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reservations_never_exceed_the_unreserved_balance() {
        let account = TokenAccount {
            balance: 100,
            reserved: 40,
        };
        assert!(account.can_reserve(60));
        assert!(!account.can_reserve(61));
        assert!(!account.can_reserve(0));
        assert!(
            !TokenAccount {
                balance: -5,
                reserved: 0
            }
            .can_reserve(1)
        );
    }

    #[test]
    fn partial_usage_charges_only_confirmed_fields_without_inventing_zeroes() {
        let usage = TokenUsage {
            input: Some(20),
            output: None,
            cache_creation_input: Some(3),
            cache_read_input: Some(2),
        };
        assert_eq!(usage.confirmed_total(), Some(25));
        assert_eq!(TokenUsage::default().confirmed_total(), None);
    }

    #[test]
    fn overflow_and_negative_provider_usage_are_rejected() {
        assert_eq!(
            TokenUsage {
                input: Some(i64::MAX),
                output: Some(1),
                ..TokenUsage::default()
            }
            .confirmed_total(),
            None
        );
        assert_eq!(
            TokenUsage {
                input: Some(-1),
                ..TokenUsage::default()
            }
            .confirmed_total(),
            None
        );
    }
}
