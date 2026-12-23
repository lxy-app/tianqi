use super::quota::TokenUsage;

/// Amounts are stored in micro units (10^-6) of the currency major unit.
/// Unit prices are micro units per one million tokens.
const MICRO_PER_MILLION_TOKENS: i128 = 1_000_000;
const MAX_UNIT_PRICE_MICROS: i64 = 1_000_000_000_000;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) enum Currency {
    Cny,
    Usd,
}

impl Currency {
    pub(crate) const ALL: [Self; 2] = [Self::Cny, Self::Usd];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Cny => "CNY",
            Self::Usd => "USD",
        }
    }

    pub(crate) fn from_str(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|currency| currency.as_str() == value)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub(crate) enum PricingError {
    #[error("model pricing is invalid")]
    InvalidPricing,
    #[error("the usage or charge is outside the supported range")]
    OutOfRange,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ChargeBasis {
    Usage,
    Reservation,
    None,
}

impl ChargeBasis {
    pub(crate) const ALL: [Self; 3] = [Self::Usage, Self::Reservation, Self::None];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Usage => "usage",
            Self::Reservation => "reservation",
            Self::None => "none",
        }
    }

    pub(crate) fn from_str(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|basis| basis.as_str() == value)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ModelPricing {
    pub(crate) currency: Currency,
    pub(crate) input: i64,
    /// Output price must stay positive so every reservation is positive.
    pub(crate) output: i64,
    pub(crate) cache_creation_input: i64,
    pub(crate) cache_read_input: i64,
}

impl ModelPricing {
    pub(crate) fn validate(&self) -> Result<(), PricingError> {
        let prices = [
            self.input,
            self.output,
            self.cache_creation_input,
            self.cache_read_input,
        ];
        if self.output == 0
            || prices
                .iter()
                .any(|price| !(0..=MAX_UNIT_PRICE_MICROS).contains(price))
        {
            return Err(PricingError::InvalidPricing);
        }
        Ok(())
    }

    /// Reserves the worst case of this request: the output cap plus an input
    /// bound. The bound is the smaller of the request byte size and the context
    /// left after the output cap, priced at the most expensive input category.
    pub(crate) fn reservation(
        self,
        max_output_tokens: u32,
        max_context_tokens: u32,
        request_bytes: u64,
    ) -> Result<i64, PricingError> {
        self.validate()?;
        if max_output_tokens == 0 {
            return Err(PricingError::OutOfRange);
        }
        let input_bound = request_bytes.min(u64::from(
            max_context_tokens.saturating_sub(max_output_tokens),
        ));
        let input_price = self
            .input
            .max(self.cache_creation_input)
            .max(self.cache_read_input);
        let numerator = i128::from(max_output_tokens) * i128::from(self.output)
            + i128::from(input_bound) * i128::from(input_price);
        ceil_micros(numerator)
    }

    /// Only confirmed usage fields are charged. Returns `None` when the
    /// upstream reported no usage at all.
    pub(crate) fn charge(self, usage: TokenUsage) -> Result<Option<i64>, PricingError> {
        self.validate()?;
        let mut numerator = 0_i128;
        let mut present = false;
        for (tokens, price) in [
            (usage.input, self.input),
            (usage.output, self.output),
            (usage.cache_creation_input, self.cache_creation_input),
            (usage.cache_read_input, self.cache_read_input),
        ] {
            if let Some(tokens) = tokens {
                if tokens < 0 {
                    return Err(PricingError::OutOfRange);
                }
                let product = i128::from(tokens)
                    .checked_mul(i128::from(price))
                    .ok_or(PricingError::OutOfRange)?;
                numerator = numerator
                    .checked_add(product)
                    .ok_or(PricingError::OutOfRange)?;
                present = true;
            }
        }
        if !present {
            return Ok(None);
        }
        ceil_micros(numerator).map(Some)
    }

    /// Charges confirmed usage; without any confirmed usage, either charges
    /// the reserved maximum or releases the reservation for zero.
    pub(crate) fn settle(
        self,
        usage: TokenUsage,
        reserved_micros: i64,
        allow_reservation_charge: bool,
    ) -> Result<(i64, ChargeBasis), PricingError> {
        if reserved_micros <= 0 {
            return Err(PricingError::OutOfRange);
        }
        Ok(match self.charge(usage)? {
            Some(charge) => (charge, ChargeBasis::Usage),
            None if allow_reservation_charge => (reserved_micros, ChargeBasis::Reservation),
            None => (0, ChargeBasis::None),
        })
    }
}

fn ceil_micros(numerator: i128) -> Result<i64, PricingError> {
    if numerator < 0 {
        return Err(PricingError::OutOfRange);
    }
    let rounded = numerator
        .checked_add(MICRO_PER_MILLION_TOKENS - 1)
        .ok_or(PricingError::OutOfRange)?
        / MICRO_PER_MILLION_TOKENS;
    i64::try_from(rounded).map_err(|_| PricingError::OutOfRange)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pricing() -> ModelPricing {
        ModelPricing {
            currency: Currency::Cny,
            input: 2_000_000,
            output: 8_000_000,
            cache_creation_input: 2_500_000,
            cache_read_input: 200_000,
        }
    }

    #[test]
    fn currency_round_trips_only_supported_values() {
        for currency in Currency::ALL {
            assert_eq!(Currency::from_str(currency.as_str()), Some(currency));
        }
        assert_eq!(Currency::from_str("cny"), None);
        assert_eq!(Currency::from_str("EUR"), None);
    }

    #[test]
    fn invalid_prices_are_rejected() {
        for invalid in [
            ModelPricing {
                output: 0,
                ..pricing()
            },
            ModelPricing {
                input: -1,
                ..pricing()
            },
            ModelPricing {
                cache_read_input: MAX_UNIT_PRICE_MICROS + 1,
                ..pricing()
            },
        ] {
            assert_eq!(invalid.validate(), Err(PricingError::InvalidPricing));
        }
        assert_eq!(pricing().validate(), Ok(()));
    }

    #[test]
    fn reservation_bounds_input_by_bytes_and_remaining_context() {
        let pricing = pricing();
        assert_eq!(pricing.reservation(1000, 32_000, 3000), Ok(15_500));
        assert_eq!(
            pricing.reservation(1000, 32_000, 100_000),
            Ok(8_000 + 77_500)
        );
        // A zero-byte request still reserves the output cap.
        assert_eq!(pricing.reservation(1, 32_000, 0), Ok(8));
        assert_eq!(
            pricing.reservation(0, 32_000, 0),
            Err(PricingError::OutOfRange)
        );
    }

    #[test]
    fn charge_totals_only_confirmed_fields_and_rounds_up_once() {
        let pricing = pricing();
        let usage = TokenUsage {
            input: Some(20),
            output: None,
            cache_creation_input: Some(3),
            cache_read_input: Some(2),
        };
        assert_eq!(pricing.charge(usage), Ok(Some(48)));
        assert_eq!(pricing.charge(TokenUsage::default()), Ok(None));
        assert_eq!(
            pricing.charge(TokenUsage {
                input: Some(1),
                ..TokenUsage::default()
            }),
            Ok(Some(2))
        );
    }

    #[test]
    fn negative_and_overflowing_usage_are_rejected() {
        let pricing = pricing();
        assert_eq!(
            pricing.charge(TokenUsage {
                input: Some(-1),
                ..TokenUsage::default()
            }),
            Err(PricingError::OutOfRange)
        );
        assert_eq!(
            pricing.charge(TokenUsage {
                input: Some(i64::MAX),
                ..TokenUsage::default()
            }),
            Err(PricingError::OutOfRange)
        );
    }

    #[test]
    fn missing_usage_uses_the_reserved_amount_only_when_allowed() {
        let pricing = pricing();
        let usage = TokenUsage::default();
        assert_eq!(
            pricing.settle(usage, 15_500, true),
            Ok((15_500, ChargeBasis::Reservation))
        );
        assert_eq!(
            pricing.settle(usage, 15_500, false),
            Ok((0, ChargeBasis::None))
        );
        assert_eq!(
            pricing.settle(
                TokenUsage {
                    input: Some(10),
                    ..TokenUsage::default()
                },
                15_500,
                true
            ),
            Ok((20, ChargeBasis::Usage))
        );
        assert_eq!(
            pricing.settle(usage, 0, true),
            Err(PricingError::OutOfRange)
        );
    }
}
