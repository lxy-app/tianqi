use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::adapter::inbound::http::control::dto::{UserResponse, format_timestamp};
use crate::application::identity::SessionView;

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct LoginParams {
    #[param(required = false)]
    return_to: Option<String>,
}

impl LoginParams {
    pub(crate) fn return_to(self) -> Option<String> {
        self.return_to
    }
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub(crate) struct CallbackParams {
    #[param(required = true)]
    code: Option<String>,
    #[param(required = true)]
    state: Option<String>,
}

impl CallbackParams {
    pub(crate) fn into_parts(self) -> Option<(String, String)> {
        self.code.zip(self.state)
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub(crate) struct SessionResponse {
    user: UserResponse,
    expires_at: String,
}

impl From<SessionView> for SessionResponse {
    fn from(session: SessionView) -> Self {
        Self {
            user: session.user.into(),
            expires_at: format_timestamp(session.expires_at),
        }
    }
}
