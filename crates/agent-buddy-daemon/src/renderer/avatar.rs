use serde::Serialize;

use crate::renderer::BannerActivity;

/// The task's presentation state. Observations and input never depend on this
/// value; each frontend can draw the same expression using its own presenter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AvatarExpression {
    WaitingForApplication,
    Observing,
    Working,
    Ready,
    Stopping,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct BannerAvatar {
    pub skin: &'static str,
    pub expression: AvatarExpression,
    pub animate: bool,
}

impl BannerAvatar {
    #[must_use]
    pub const fn from_activity(activity: BannerActivity, motion_enabled: bool) -> Self {
        let expression = match activity {
            BannerActivity::Connecting | BannerActivity::Waiting => {
                AvatarExpression::WaitingForApplication
            }
            BannerActivity::Observing | BannerActivity::Recording => AvatarExpression::Observing,
            BannerActivity::PointerInput
            | BannerActivity::KeyboardInput
            | BannerActivity::Navigating
            | BannerActivity::Operating => AvatarExpression::Working,
            BannerActivity::Ready => AvatarExpression::Ready,
            BannerActivity::Stopping => AvatarExpression::Stopping,
        };
        Self {
            skin: "voxy",
            expression,
            animate: motion_enabled
                && !matches!(
                    expression,
                    AvatarExpression::Ready | AvatarExpression::Stopping
                ),
        }
    }

    /// Paint-ready position of the avatar within its own icon rectangle.
    /// The fixed logical units also let non-native presenters share the pose.
    #[must_use]
    pub fn pose(self, elapsed_ms: u64) -> [i8; 2] {
        if !self.animate {
            return [0, 0];
        }
        let (cadence, poses): (u64, &[[i8; 2]]) = match self.expression {
            AvatarExpression::WaitingForApplication => (
                100,
                &[
                    [0, 0],
                    [1, -1],
                    [1, -2],
                    [1, -1],
                    [0, 0],
                    [-1, -1],
                    [-1, -2],
                    [-1, -1],
                ],
            ),
            AvatarExpression::Observing => (
                210,
                &[
                    [0, 0],
                    [-1, 0],
                    [-2, 0],
                    [-2, 0],
                    [-1, 0],
                    [0, 0],
                    [1, 0],
                    [2, 0],
                    [2, 0],
                    [1, 0],
                ],
            ),
            AvatarExpression::Working => (150, &[[1, 0], [1, -1], [2, -1], [1, 0]]),
            AvatarExpression::Ready | AvatarExpression::Stopping => return [0, 0],
        };
        poses[((elapsed_ms / cadence) % poses.len() as u64) as usize]
    }
}
