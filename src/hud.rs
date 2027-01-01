//! Chunky 90s arcade vehicular-combat HUD.
//!
//! Drawn over the arena view: a green radar with pickup blips, an Enemies banner,
//! player & target HP readouts, active weapon + ammo counter, and charge-pad prompts.

use crate::combat::ChargePad;
use crate::weapons::{PickupKind, WeaponKind};
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

/// Arena half-extent used to scale the radar. Matches the ground collider.
pub const RADAR_EXTENT: f32 = 20.0;

const NEON: Color32 = Color32::from_rgb(40, 255, 70);
const NEON_DIM: Color32 = Color32::from_rgb(20, 150, 40);
const TITLE: Color32 = Color32::from_rgb(80, 255, 90);
const RADAR_FILL: Color32 = Color32::from_rgb(0, 18, 0);
const BANNER_FILL: Color32 = Color32::from_rgb(0, 70, 8);
const PLAYER_BLIP: Color32 = Color32::from_rgb(240, 255, 240);
const ENEMY_BLIP: Color32 = Color32::from_rgb(255, 48, 32);
const ENEMY_DEAD: Color32 = Color32::from_rgb(120, 40, 40);
const PAD_BLIP: Color32 = Color32::from_rgb(40, 220, 255);
const PAD_DIM: Color32 = Color32::from_rgb(20, 90, 110);
const LANDMARK_BLIP: Color32 = Color32::from_rgb(230, 190, 60);
const SEEKER_BLIP: Color32 = Color32::from_rgb(255, 195, 45);
const SHRAPNEL_BLIP: Color32 = Color32::from_rgb(255, 115, 35);
const REPAIR_BLIP: Color32 = Color32::from_rgb(60, 255, 130);
const WEAPON_GOLD: Color32 = Color32::from_rgb(255, 220, 70);
const HP_WARN: Color32 = Color32::from_rgb(255, 185, 40);
const HP_CRIT: Color32 = Color32::from_rgb(255, 64, 48);
const SHADOW: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 230);

const RADAR_SIZE: f32 = 168.0;
const RADAR_BORDER: f32 = 5.0;

/// Radar marker for an available arena pickup.
#[derive(Clone, Copy, Debug)]
pub struct PickupBlip {
    pub x: f32,
    pub z: f32,
    pub kind: PickupKind,
}

/// One frame of HUD state, gathered from the game without changing combat.
#[derive(Clone, Debug)]
pub struct Frame {
    pub player_x: f32,
    pub player_z: f32,
    pub player_forward_x: f32,
    pub player_forward_z: f32,
    pub player_hp: f32,
    pub player_max_hp: f32,
    pub opponent_alive: bool,
    pub opponent_hp: f32,
    pub opponent_max_hp: f32,
    pub opponent_x: f32,
    pub opponent_z: f32,
    pub charge: ChargePad,
    pub pad_x: f32,
    pub pad_z: f32,
    pub landmark_x: f32,
    pub landmark_z: f32,
    pub weapon: WeaponKind,
    pub weapon_ammo: Option<u32>,
    pub seeker_ammo: u32,
    pub shrapnel_ammo: u32,
    pub pickups: Vec<PickupBlip>,
}

/// Living opponents shown on the Enemies banner.
pub fn enemy_count(opponent_alive: bool) -> u32 {
    u32::from(opponent_alive)
}

/// Current weapon readout: real name, real damage, and ammo (None = infinite).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WeaponReadout {
    pub name: &'static str,
    pub damage: i32,
    pub ammo: Option<u32>,
}

pub fn weapon_readout(weapon: WeaponKind, ammo: Option<u32>, charge: ChargePad) -> WeaponReadout {
    let mult = if charge.armed() { 2 } else { 1 };
    let name = if charge.armed() && weapon == WeaponKind::Cannon {
        "OVERCHARGE"
    } else {
        weapon.label()
    };
    WeaponReadout {
        name,
        damage: weapon.display_damage() * mult,
        ammo,
    }
}

pub fn ammo_text(ammo: Option<u32>) -> String {
    match ammo {
        None => "INF".to_string(),
        Some(n) => format!("{n}"),
    }
}

/// Turbo is not in the game yet. Never invent a gauge or a number.
pub const TURBO_LABEL: &str = "TURBO — unavailable";

pub fn turbo_label() -> &'static str {
    TURBO_LABEL
}

pub fn charge_prompt(charge: ChargePad, opponent_alive: bool) -> &'static str {
    if !opponent_alive {
        "TARGET DESTROYED    R: RESTART"
    } else if charge.armed() {
        "OVERCHARGE READY — NEXT SHOT 2X"
    } else if charge.available() {
        "DRIVE OVER THE PAD FOR OVERCHARGE"
    } else {
        "OVERCHARGE SPENT"
    }
}

/// Map a world XZ point into radar space: (0, 0) is the player, +Y is
/// vehicle forward, +X is right, scaled so extent maps to 1.0.
pub fn radar_local(
    player_x: f32,
    player_z: f32,
    forward_x: f32,
    forward_z: f32,
    world_x: f32,
    world_z: f32,
    extent: f32,
) -> (f32, f32) {
    let dx = world_x - player_x;
    let dz = world_z - player_z;
    let flen = (forward_x * forward_x + forward_z * forward_z).sqrt();
    let (fx, fz) = if flen < 1e-6 {
        (0.0, 1.0)
    } else {
        (forward_x / flen, forward_z / flen)
    };
    let right = dx * fz + dz * (-fx);
    let fwd = dx * fx + dz * fz;
    let e = if extent.abs() < 1e-6 { 1.0 } else { extent };
    (right / e, fwd / e)
}

fn paint_text(
    painter: &egui::Painter,
    pos: Pos2,
    align: Align2,
    font: FontId,
    color: Color32,
    text: &str,
) {
    for offset in [
        vec2(2.0, 2.0),
        vec2(1.0, 1.0),
        vec2(-1.0, 0.0),
        vec2(0.0, -1.0),
    ] {
        painter.text(pos + offset, align, text, font.clone(), SHADOW);
    }
    painter.text(pos, align, text, font, color);
}

fn radar_to_screen(center: Pos2, half: f32, local: (f32, f32)) -> Pos2 {
    let x = local.0.clamp(-1.05, 1.05);
    let y = local.1.clamp(-1.05, 1.05);
    pos2(center.x + x * half, center.y - y * half)
}

fn draw_radar(painter: &egui::Painter, rect: Rect, frame: &Frame) {
    painter.rect_filled(rect, 0.0, RADAR_FILL);
    painter.rect_stroke(
        rect,
        0.0,
        Stroke::new(RADAR_BORDER, NEON),
        StrokeKind::Inside,
    );

    let inner = rect.shrink(RADAR_BORDER + 6.0);
    let center = inner.center();
    let half = inner.width() * 0.5;

    let map = |x, z| {
        radar_to_screen(
            center,
            half,
            radar_local(
                frame.player_x,
                frame.player_z,
                frame.player_forward_x,
                frame.player_forward_z,
                x,
                z,
                RADAR_EXTENT,
            ),
        )
    };

    let corners = [
        map(-RADAR_EXTENT, -RADAR_EXTENT),
        map(RADAR_EXTENT, -RADAR_EXTENT),
        map(RADAR_EXTENT, RADAR_EXTENT),
        map(-RADAR_EXTENT, RADAR_EXTENT),
        map(-RADAR_EXTENT, -RADAR_EXTENT),
    ];
    painter.add(egui::Shape::line(
        corners.to_vec(),
        Stroke::new(1.0_f32, NEON_DIM),
    ));

    painter.line_segment(
        [pos2(center.x, inner.top()), pos2(center.x, inner.bottom())],
        Stroke::new(1.0_f32, Color32::from_rgb(0, 50, 10)),
    );
    painter.line_segment(
        [pos2(inner.left(), center.y), pos2(inner.right(), center.y)],
        Stroke::new(1.0_f32, Color32::from_rgb(0, 50, 10)),
    );

    let mark = map(frame.landmark_x, frame.landmark_z);
    let tri = vec![
        pos2(mark.x, mark.y - 6.0),
        pos2(mark.x + 5.0, mark.y + 4.0),
        pos2(mark.x - 5.0, mark.y + 4.0),
    ];
    painter.add(egui::Shape::convex_polygon(
        tri,
        LANDMARK_BLIP,
        Stroke::NONE,
    ));

    // Arena weapon & repair pickup blips.
    for pickup in &frame.pickups {
        let pos = map(pickup.x, pickup.z);
        let color = match pickup.kind {
            PickupKind::SeekerAmmo(_) => SEEKER_BLIP,
            PickupKind::ShrapnelAmmo(_) => SHRAPNEL_BLIP,
            PickupKind::Repair(_) => REPAIR_BLIP,
        };
        painter.rect_filled(Rect::from_center_size(pos, vec2(6.0, 6.0)), 1.0, color);
    }

    let pad = map(frame.pad_x, frame.pad_z);
    let pad_color = if frame.charge.available() {
        PAD_BLIP
    } else {
        PAD_DIM
    };
    let pr = 4.0;
    painter.rect_filled(
        Rect::from_center_size(pad, vec2(pr * 2.0, pr * 2.0)),
        0.0,
        pad_color,
    );

    let enemy = map(frame.opponent_x, frame.opponent_z);
    let enemy_color = if frame.opponent_alive {
        ENEMY_BLIP
    } else {
        ENEMY_DEAD
    };
    painter.circle_filled(enemy, 5.0, enemy_color);

    let tip = pos2(center.x, center.y - 8.0);
    let chevron = vec![
        tip,
        pos2(center.x + 6.0, center.y + 6.0),
        pos2(center.x, center.y + 2.0),
        pos2(center.x - 6.0, center.y + 6.0),
    ];
    painter.add(egui::Shape::convex_polygon(
        chevron,
        PLAYER_BLIP,
        Stroke::NONE,
    ));
}

/// Paint the arcade combat HUD into ui.max_rect().
pub fn draw(ui: &mut Ui, frame: &Frame) {
    let rect = ui.max_rect();
    ui.allocate_rect(rect, Sense::hover());
    let painter = ui.painter().clone();

    let radar = Rect::from_min_size(rect.min + vec2(16.0, 16.0), vec2(RADAR_SIZE, RADAR_SIZE));
    draw_radar(&painter, radar, frame);

    paint_text(
        &painter,
        pos2(radar.left(), radar.bottom() + 6.0),
        Align2::LEFT_TOP,
        FontId::proportional(28.0),
        TITLE,
        "SCREECH",
    );

    // Player HP bar directly beneath the title.
    let hp_frac = if frame.player_max_hp > 0.0 {
        (frame.player_hp / frame.player_max_hp).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let hp_color = if hp_frac > 0.6 {
        NEON
    } else if hp_frac > 0.3 {
        HP_WARN
    } else {
        HP_CRIT
    };
    let bar_rect = Rect::from_min_size(
        pos2(radar.left(), radar.bottom() + 40.0),
        vec2(RADAR_SIZE, 16.0),
    );
    painter.rect_filled(
        bar_rect,
        2.0,
        Color32::from_rgba_premultiplied(0, 18, 0, 220),
    );
    let fill_rect = Rect::from_min_size(
        bar_rect.min + vec2(2.0, 2.0),
        vec2((bar_rect.width() - 4.0) * hp_frac, bar_rect.height() - 4.0),
    );
    if fill_rect.width() > 0.5 {
        painter.rect_filled(fill_rect, 1.0, hp_color);
    }
    painter.rect_stroke(
        bar_rect,
        2.0,
        Stroke::new(1.5_f32, hp_color),
        StrokeKind::Inside,
    );
    paint_text(
        &painter,
        pos2(bar_rect.left(), bar_rect.bottom() + 3.0),
        Align2::LEFT_TOP,
        FontId::proportional(13.0),
        hp_color,
        &format!("ARMOR  {:.0}/{:.0}", frame.player_hp, frame.player_max_hp),
    );

    let enemies = format!("Enemies: {}", enemy_count(frame.opponent_alive));
    let banner_font = FontId::proportional(22.0);
    let banner_galley = painter.layout_no_wrap(enemies.clone(), banner_font.clone(), NEON);
    let banner_size = banner_galley.size() + vec2(28.0, 12.0);
    let banner = Rect::from_center_size(
        pos2(rect.center().x, rect.top() + 16.0 + banner_size.y * 0.5),
        banner_size,
    );
    painter.rect_filled(banner, 2.0, BANNER_FILL);
    painter.rect_stroke(banner, 2.0, Stroke::new(2.0_f32, NEON), StrokeKind::Inside);
    painter.galley(
        pos2(
            banner.center().x - banner_galley.size().x * 0.5,
            banner.center().y - banner_galley.size().y * 0.5,
        ),
        banner_galley,
        NEON,
    );

    if frame.opponent_alive {
        let hp = format!(
            "TARGET  {:.0}/{:.0}",
            frame.opponent_hp, frame.opponent_max_hp
        );
        let hp_font = FontId::proportional(16.0);
        let hp_galley = painter.layout_no_wrap(hp.clone(), hp_font.clone(), NEON);
        let hp_pos = pos2(banner.center().x, banner.bottom() + 6.0);
        let hp_plate = Rect::from_center_size(
            pos2(hp_pos.x, hp_pos.y + hp_galley.size().y * 0.5),
            hp_galley.size() + vec2(16.0, 6.0),
        );
        painter.rect_filled(
            hp_plate,
            2.0,
            Color32::from_rgba_premultiplied(0, 16, 0, 220),
        );
        paint_text(&painter, hp_pos, Align2::CENTER_TOP, hp_font, NEON, &hp);
    }

    let prompt = charge_prompt(frame.charge, frame.opponent_alive);
    let prompt_color = if !frame.opponent_alive || frame.charge.armed() {
        WEAPON_GOLD
    } else {
        NEON
    };
    paint_text(
        &painter,
        pos2(rect.left() + 16.0, rect.bottom() - 44.0),
        Align2::LEFT_BOTTOM,
        FontId::proportional(16.0),
        prompt_color,
        prompt,
    );
    paint_text(
        &painter,
        pos2(rect.left() + 16.0, rect.bottom() - 16.0),
        Align2::LEFT_BOTTOM,
        FontId::proportional(14.0),
        NEON_DIM,
        "WASD DRIVE   F FIRE   1-3/Q WEAPON   R RESTART   ESC QUIT",
    );

    let weapon = weapon_readout(frame.weapon, frame.weapon_ammo, frame.charge);
    let weapon_color = if frame.charge.armed() {
        WEAPON_GOLD
    } else {
        match frame.weapon {
            WeaponKind::Cannon => NEON,
            WeaponKind::Seeker => SEEKER_BLIP,
            WeaponKind::Shrapnel => SHRAPNEL_BLIP,
        }
    };
    let right = rect.right() - 20.0;
    let bottom = rect.bottom() - 16.0;
    paint_text(
        &painter,
        pos2(right, bottom),
        Align2::RIGHT_BOTTOM,
        FontId::proportional(16.0),
        NEON_DIM,
        turbo_label(),
    );
    // Compact arsenal strip showing all three weapons and ammo.
    let strip = format!(
        "[1] CANNON   [2] SEEKER:{}   [3] SHRAPNEL:{}",
        frame.seeker_ammo, frame.shrapnel_ammo
    );
    paint_text(
        &painter,
        pos2(right, bottom - 22.0),
        Align2::RIGHT_BOTTOM,
        FontId::proportional(13.0),
        NEON_DIM,
        &strip,
    );
    // Big ammo counter + damage sub-label.
    paint_text(
        &painter,
        pos2(right, bottom - 42.0),
        Align2::RIGHT_BOTTOM,
        FontId::proportional(48.0),
        weapon_color,
        &ammo_text(weapon.ammo),
    );
    paint_text(
        &painter,
        pos2(right, bottom - 94.0),
        Align2::RIGHT_BOTTOM,
        FontId::proportional(20.0),
        weapon_color,
        &format!("{}  ({} DMG)", weapon.name, weapon.damage),
    );
    paint_text(
        &painter,
        pos2(right, bottom - 118.0),
        Align2::RIGHT_BOTTOM,
        FontId::proportional(13.0),
        NEON_DIM,
        if frame.charge.armed() {
            "WEAPON — OVERCHARGE 2X"
        } else {
            "WEAPON / AMMO"
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enemy_banner_counts_only_a_living_target() {
        assert_eq!(enemy_count(true), 1);
        assert_eq!(enemy_count(false), 0);
    }

    #[test]
    fn turbo_is_labeled_unavailable_without_a_number() {
        assert_eq!(turbo_label(), "TURBO — unavailable");
        assert!(
            !turbo_label().chars().any(|c| c.is_ascii_digit()),
            "turbo must not invent a gauge value, got {:?}",
            turbo_label()
        );
    }

    #[test]
    fn weapon_readout_uses_real_weapon_damage_and_ammo() {
        assert_eq!(
            weapon_readout(WeaponKind::Cannon, None, ChargePad::Available),
            WeaponReadout {
                name: "CANNON",
                damage: 25,
                ammo: None,
            }
        );
        assert_eq!(
            weapon_readout(WeaponKind::Cannon, None, ChargePad::Armed),
            WeaponReadout {
                name: "OVERCHARGE",
                damage: 50,
                ammo: None,
            }
        );
        assert_eq!(
            weapon_readout(WeaponKind::Seeker, Some(3), ChargePad::Armed),
            WeaponReadout {
                name: "SEEKER",
                damage: 80,
                ammo: Some(3),
            }
        );
        assert_eq!(
            weapon_readout(WeaponKind::Shrapnel, Some(4), ChargePad::Spent),
            WeaponReadout {
                name: "SHRAPNEL",
                damage: 60,
                ammo: Some(4),
            }
        );
        assert_eq!(ammo_text(None), "INF");
        assert_eq!(ammo_text(Some(3)), "3");
    }

    #[test]
    fn charge_prompts_fold_pad_and_restart_into_the_hud() {
        assert_eq!(
            charge_prompt(ChargePad::Available, true),
            "DRIVE OVER THE PAD FOR OVERCHARGE"
        );
        assert_eq!(
            charge_prompt(ChargePad::Armed, true),
            "OVERCHARGE READY — NEXT SHOT 2X"
        );
        assert_eq!(charge_prompt(ChargePad::Spent, true), "OVERCHARGE SPENT");
        assert_eq!(
            charge_prompt(ChargePad::Available, false),
            "TARGET DESTROYED    R: RESTART"
        );
    }

    #[test]
    fn radar_puts_forward_targets_up_and_a_left_pad_on_the_left() {
        let opponent = radar_local(0.0, 0.0, 0.0, 1.0, 0.0, 8.0, 20.0);
        assert!(
            opponent.0.abs() < 1e-5 && (opponent.1 - 0.4).abs() < 1e-5,
            "opponent should be straight ahead, got {opponent:?}"
        );
        let pad = radar_local(0.0, 0.0, 0.0, 1.0, -4.0, 4.0, 20.0);
        assert!(pad.0 < 0.0 && pad.1 > 0.0);
        let turned = radar_local(0.0, 0.0, 1.0, 0.0, 0.0, 8.0, 20.0);
        assert!(turned.0 < 0.0 && turned.1.abs() < 1e-5);
    }
}
