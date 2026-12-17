use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

/// Numbers that shape the fight. The game and the headless runner load these from `assets/tuning.ron`.
#[derive(Resource, Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Tuning {
    pub infantry_speed: f32,
    pub vehicle_speed: f32,
    pub rifle_range: f32,
    pub launcher_range: f32,
    pub cannon_range: f32,
    /// Aim error in radians for a steady, unsuppressed shooter.
    pub rifle_spread: f32,
    pub cannon_spread: f32,
    pub rifle_damage: f32,
    pub shell_damage: f32,
    pub shell_radius: f32,
    /// Suppression added by a round passing within 4 m.
    pub near_miss_shock: f32,
    /// Seconds between bursts or shells.
    pub rifle_reload: f32,
    pub launcher_reload: f32,
    pub cannon_reload: f32,
    /// Units within this distance of the focus think every `near_period` ticks, the rest every `far_period`.
    pub focus_radius: f32,
    pub near_period: u32,
    pub far_period: u32,
    /// Seconds before a casualty is replaced, and how far behind the squad, when reinforcement is on.
    pub respawn_seconds: f32,
    pub respawn_distance: f32,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            infantry_speed: 4.0,
            vehicle_speed: 9.0,
            rifle_range: 300.0,
            launcher_range: 350.0,
            cannon_range: 600.0,
            rifle_spread: 0.016,
            cannon_spread: 0.008,
            rifle_damage: 45.0,
            shell_damage: 130.0,
            shell_radius: 7.0,
            near_miss_shock: 0.07,
            rifle_reload: 1.6,
            launcher_reload: 12.0,
            cannon_reload: 5.0,
            focus_radius: 700.0,
            near_period: 4,
            far_period: 8,
            respawn_seconds: 10.0,
            respawn_distance: 180.0,
        }
    }
}
