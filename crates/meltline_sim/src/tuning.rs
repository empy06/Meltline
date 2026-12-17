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

    /// A full load: bursts for rifles and carriers, shells for launchers and tanks.
    pub rifle_bursts: f32,
    pub launcher_shells: f32,
    pub cannon_shells: f32,
    pub carrier_bursts: f32,
    /// Chance that cover stops a round that would have hit: on the move, dug in, and pinned flat.
    pub cover_moving: f32,
    pub cover_still: f32,
    pub cover_prone: f32,
    /// Share of infantry casualties who are wounded, not killed, and how long they last without help.
    pub wounded_share: f32,
    pub wounded_seconds: f32,

    /// A company asks for ammunition below this share of a full load, and for MEDEVAC from this many wounded.
    pub resupply_below: f32,
    pub medevac_from: u32,
    pub soldiers_per_pallet: f32,
    pub withdraw_distance: f32,
    /// Morale a company gains when a request is answered, and how long that takes to fade.
    pub relief_morale: f32,
    pub relief_seconds: f32,

    /// Seconds each hop takes, shortest and longest. Up: company to battalion, battalion to the board.
    pub battalion_delay: (f32, f32),
    pub board_delay: (f32, f32),
    /// Down: battalion to company, company to squads.
    pub company_delay: (f32, f32),
    pub squad_delay: (f32, f32),

    /// AI support pilots on each side, until the player has a vehicle.
    pub pilots: u32,
    pub flight_seconds: (f32, f32),
    pub turnaround_seconds: f32,
    pub pallets_per_flight: u32,
    pub seats_per_flight: u32,
    /// How close troops must be to a drop or a landing to use it.
    pub pickup_radius: f32,

    /// Fire at the player's aircraft: shots per second from each rifleman in range, aim error, and damage out of 100.
    pub air_rifle_rate: f32,
    pub air_spread: f32,
    pub air_bullet_damage: f32,
    pub missile_range: f32,
    pub missile_speed: f32,
    /// Radians per second.
    pub missile_turn: f32,
    pub missile_damage: f32,
    /// Seconds between launches, shortest and longest.
    pub missile_gap: (f32, f32),
    /// Chance that one decoy fools one missile. Each drop releases four.
    pub decoy_chance: f32,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            infantry_speed: 5.0,
            vehicle_speed: 9.0,
            rifle_range: 400.0,
            launcher_range: 400.0,
            cannon_range: 600.0,
            rifle_spread: 0.045,
            cannon_spread: 0.012,
            rifle_damage: 45.0,
            shell_damage: 130.0,
            shell_radius: 6.0,
            near_miss_shock: 0.04,
            rifle_reload: 1.6,
            launcher_reload: 12.0,
            cannon_reload: 6.0,
            focus_radius: 700.0,
            near_period: 4,
            far_period: 8,
            respawn_seconds: 5.0,
            respawn_distance: 80.0,
            rifle_bursts: 220.0,
            launcher_shells: 18.0,
            cannon_shells: 60.0,
            carrier_bursts: 260.0,
            cover_moving: 0.55,
            cover_still: 0.9,
            cover_prone: 0.95,
            wounded_share: 0.65,
            wounded_seconds: 600.0,
            resupply_below: 0.45,
            medevac_from: 5,
            soldiers_per_pallet: 20.0,
            withdraw_distance: 320.0,
            relief_morale: 0.25,
            relief_seconds: 480.0,
            battalion_delay: (20.0, 50.0),
            board_delay: (30.0, 80.0),
            company_delay: (15.0, 40.0),
            squad_delay: (3.0, 8.0),
            pilots: 10,
            flight_seconds: (60.0, 140.0),
            turnaround_seconds: 80.0,
            pallets_per_flight: 5,
            seats_per_flight: 14,
            pickup_radius: 170.0,
            air_rifle_rate: 0.09,
            air_spread: 0.028,
            air_bullet_damage: 0.7,
            missile_range: 900.0,
            missile_speed: 150.0,
            missile_turn: 1.1,
            missile_damage: 24.0,
            missile_gap: (20.0, 40.0),
            decoy_chance: 0.4,
        }
    }
}
