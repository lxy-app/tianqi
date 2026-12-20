#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct MoneyAccount {
    pub(crate) balance: i64,
    pub(crate) reserved: i64,
}

impl MoneyAccount {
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
        let account = MoneyAccount {
            balance: 100,
            reserved: 40,
        };
        assert!(account.can_reserve(60));
        assert!(!account.can_reserve(61));
        assert!(!account.can_reserve(0));
        assert!(
            !MoneyAccount {
                balance: -5,
                reserved: 0
            }
            .can_reserve(1)
        );
    }

    #[test]
    fn usage_merge_only_overwrites_present_fields() {
        let mut usage = TokenUsage {
            input: Some(10),
            output: None,
            cache_creation_input: Some(1),
            cache_read_input: None,
        };
        usage.merge(TokenUsage {
            input: None,
            output: Some(4),
            cache_creation_input: None,
            cache_read_input: None,
        });
        assert_eq!(
            usage,
            TokenUsage {
                input: Some(10),
                output: Some(4),
                cache_creation_input: Some(1),
                cache_read_input: None,
            }
        );
    }
}
