mod camera;
mod cars;
mod combat;
mod config;
mod hud;
mod lamps;
mod props;
mod vfx;
mod weapons;

use std::{f32::consts, fs, mem, ops, path::PathBuf, time};

#[derive(Clone)]
struct Wheel {
    object: blade_engine::ObjectHandle,
    spin_joint: blade_engine::JointHandle,
    suspender: Option<blade_engine::ObjectHandle>,
    steer_joint: Option<blade_engine::JointHandle>,
}

struct Vehicle {
    body_handle: blade_engine::ObjectHandle,
    /// Visual-only hull rigidly attached to the body, swapped as the car is damaged.
    shell: blade_engine::ObjectHandle,
    combat: combat::Combat,
    body: cars::Body,
    damage: cars::Damage,
    visual_pose: (glam::Vec3, glam::Vec3),
    jump_impulse: f32,
    roll_impulse: f32,
    wheels: Vec<Wheel>,
}

struct Projectile {
    handle: blade_engine::ObjectHandle,
    kind: weapons::WeaponKind,
    age: f32,
    lifetime: f32,
    damage: f32,
}

struct PickupSlot {
    pickup: weapons::ArenaPickup,
    visual: Option<blade_engine::ObjectHandle>,
}

/// Parked dummy mecho across the arena — HP drops when projectiles hit it.
struct Opponent {
    handle: blade_engine::ObjectHandle,
    combat: combat::Combat,
    body: cars::Body,
    damage: cars::Damage,
}

const PROJECTILE_SPEED: f32 = 45.0;
const PROJECTILE_LIFETIME: f32 = 3.0;
const PROJECTILE_GRACE: f32 = 0.12;
const PROJECTILE_RADIUS: f32 = 0.18;
use combat::{MAX_HP as OPPONENT_MAX_HP, PROJECTILE_DAMAGE};
/// Ahead of default spawn (+Z) so the smoke F-fire can reach it.
const OPPONENT_SPAWN: [f32; 3] = [0.0, 2.0, 8.0];
const CHARGE_PAD: [f32; 3] = [-4.0, 1.01, 4.0];
const SMOKE_FRAMES: u32 = 90;
/// Settle frames for `--screenshot` / `--screenshot-play` (no combat).
const SCREENSHOT_FRAMES: u32 = 120;
const SCREENSHOT_WIDTH: u32 = 1280;
const SCREENSHOT_HEIGHT: u32 = 720;

/// Play chase camera. Combat aiming is independent of this.
fn play_camera() -> config::Camera {
    config::Camera {
        distance: 8.0,
        azimuth: 0.0,
        altitude: 0.35,
        speed: 8.0,
        target: [0.0, 1.4, 2.0],
        fov: 1.0,
    }
}

/// Pulled back so official after shots show the full landmark against the sky.
fn official_screenshot_camera() -> config::Camera {
    config::Camera {
        distance: 22.0,
        azimuth: 0.0,
        altitude: 0.12,
        speed: 8.0,
        target: [0.0, 2.8, 6.0],
        fov: 1.25,
    }
}

/// Screenshot-only camera from `--camera distance,azimuth,altitude,tx,ty,tz,fov`.
fn camera_override() -> Option<config::Camera> {
    let values: Vec<f32> = arg_value("--camera")?
        .split(',')
        .map(|v| v.trim().parse().ok())
        .collect::<Option<_>>()?;
    let [distance, azimuth, altitude, tx, ty, tz, fov] = values[..] else {
        return None;
    };
    Some(config::Camera {
        distance,
        azimuth,
        altitude,
        speed: 8.0,
        target: [tx, ty, tz],
        fov,
    })
}

struct ScreenshotRequest {
    path: PathBuf,
    /// When true, use `official_screenshot_camera`; otherwise the play chase.
    official: bool,
}

fn screenshot_arg() -> Option<ScreenshotRequest> {
    let mut args = std::env::args();
    while let Some(arg) = args.next() {
        if arg == "--screenshot" {
            return args.next().map(|path| ScreenshotRequest {
                path: PathBuf::from(path),
                official: true,
            });
        }
        if arg == "--screenshot-play" {
            return args.next().map(|path| ScreenshotRequest {
                path: PathBuf::from(path),
                official: false,
            });
        }
    }
    None
}

fn projectile_object_config(kind: weapons::WeaponKind) -> blade_engine::config::Object {
    let (scale, radius, density) = match kind {
        weapons::WeaponKind::Cannon => (PROJECTILE_RADIUS * 2.0, PROJECTILE_RADIUS, 40.0),
        weapons::WeaponKind::Seeker => (1.0, 0.22, 20.0),
        weapons::WeaponKind::Shrapnel => (1.0, 0.14, 25.0),
    };
    blade_engine::config::Object {
        name: format!("projectile/{}", kind.label()),
        visuals: vec![blade_engine::config::Visual {
            model: kind.model_name().to_string(),
            scale,
            ..Default::default()
        }],
        colliders: vec![blade_engine::config::Collider {
            density,
            shape: blade_engine::config::Shape::Ball { radius },
            friction: 0.05,
            // Must stay 0.0: Blade samples contacts once per update.
            restitution: 0.0,
            pos: [0.0; 3].into(),
            rot: [0.0; 3].into(),
        }],
        additional_mass: None,
    }
}

/// Visual-only lift so a parked car's tires touch the plaza (the collider is taller).
const OPPONENT_VISUAL_LIFT: f32 = -0.6;

/// Parked opponent: Screech-built hull in the red livery for its damage state.
fn opponent_object_config(body: cars::Body, damage: cars::Damage) -> blade_engine::config::Object {
    blade_engine::config::Object {
        name: "opponent/body".to_string(),
        visuals: cars::static_visuals(body, cars::Team::Red, damage, OPPONENT_VISUAL_LIFT),
        colliders: vec![blade_engine::config::Collider {
            density: 100.0,
            // Taller than the visual mesh so forward shots at body height connect.
            shape: blade_engine::config::Shape::Cuboid {
                half: [0.8, 0.9, 1.3].into(),
            },
            friction: 1.0,
            restitution: 0.0,
            pos: [0.0; 3].into(),
            rot: [0.0; 3].into(),
        }],
        additional_mass: None,
    }
}

/// Parked opponent pose: ahead of the player, facing back at them.
fn opponent_transform() -> blade_engine::Transform {
    blade_engine::Transform {
        position: glam::Vec3::from(OPPONENT_SPAWN).into(),
        orientation: glam::Quat::from_rotation_y(consts::PI).into(),
    }
}

/// Value of a `--flag value` command-line pair.
fn arg_value(flag: &str) -> Option<String> {
    let mut args = std::env::args();
    while let Some(arg) = args.next() {
        if arg == flag {
            return args.next();
        }
    }
    None
}

fn car_body_arg(flag: &str, default: cars::Body) -> cars::Body {
    arg_value(flag)
        .and_then(|name| cars::Body::parse(&name))
        .unwrap_or(default)
}

struct Game {
    // engine stuff
    engine: blade_engine::Engine,
    last_physics_update: time::Instant,
    last_camera_update: time::Instant,
    last_camera_base_quat: glam::Quat,
    is_paused: bool,
    // windowing
    window: winit::window::Window,
    egui_state: egui_winit::State,
    egui_viewport_id: egui::ViewportId,
    // game data
    _ground_handle: blade_engine::ObjectHandle,
    vehicle: Vehicle,
    opponent: Opponent,
    projectiles: Vec<Projectile>,
    arsenal: weapons::Arsenal,
    pickups: Vec<PickupSlot>,
    props: Vec<props::DestructibleProp>,
    charge: combat::ChargePad,
    charge_pad_visual: Option<blade_engine::ObjectHandle>,
    lamps: lamps::Lamps,
    vfx: vfx::Vfx,
    spring_cam: camera::SpringCamera,
    steer_input: f32,
    ram_cooldown: f32,
    cam_config: config::Camera,
    spawn_pos: glam::Vec3,
    /// When set, decrement each redraw and quit at 0 (CI / lavapipe smoke).
    smoke_frames_left: Option<u32>,
    /// When set (and smoke is not), settle then exit so a wrapper can grab the frame.
    screenshot_frames_left: Option<u32>,
    /// Hide the engine debug side panel; the TM2 HUD still draws over the arena.
    screenshot_mode: bool,
    /// When set, the frame camera uses this instead of `cam_config` (official shots).
    screenshot_camera: Option<config::Camera>,
    /// Optional scripted action during screenshot settle for deterministic feature captures.
    demo_action: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
struct Isometry {
    position: glam::Vec3,
    orientation: glam::Quat,
}
impl From<blade_engine::Transform> for Isometry {
    fn from(transform: blade_engine::Transform) -> Self {
        Self {
            position: transform.position.into(),
            orientation: transform.orientation.into(),
        }
    }
}
impl Isometry {
    fn inverse(&self) -> Self {
        let orientation = self.orientation.inverse();
        Self {
            position: orientation * -self.position,
            orientation,
        }
    }

    fn to_blade(&self) -> blade_engine::Transform {
        blade_engine::Transform {
            position: self.position.into(),
            orientation: self.orientation.into(),
        }
    }
}
impl ops::Mul<Isometry> for Isometry {
    type Output = Self;
    fn mul(self, other: Self) -> Self {
        Self {
            position: self.orientation * other.position + self.position,
            orientation: self.orientation * other.orientation,
        }
    }
}

#[derive(Debug)]
struct QuitEvent;

impl Drop for Game {
    fn drop(&mut self) {
        self.engine.destroy();
    }
}

impl Game {
    fn new(event_loop: &winit::event_loop::ActiveEventLoop) -> Self {
        log::info!("Initializing Rusted-Metal (Screech)");

        let screenshot = screenshot_arg();
        let mut window_attributes =
            winit::window::Window::default_attributes().with_title("Rusted-Metal");
        if screenshot.is_some() {
            window_attributes = window_attributes
                .with_inner_size(winit::dpi::PhysicalSize::new(
                    SCREENSHOT_WIDTH,
                    SCREENSHOT_HEIGHT,
                ))
                .with_decorations(false)
                .with_position(winit::dpi::PhysicalPosition::new(0, 0));
        }

        let window = event_loop.create_window(window_attributes).unwrap();

        let cam_config = play_camera();

        // Resolve assets relative to the crate root so `cargo run` works from any cwd.
        let data_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data");
        // WGSL sources ship inside blade-render; no need to vendor under data/shaders.
        let shader_path = blade_render::shader_dir();
        // Lavapipe has no ray-query; default to raster. Set SCREECH_RT=1 for RayTracer.
        let render_backend = if std::env::var_os("SCREECH_RT").is_some() {
            blade_engine::config::RenderBackend::RayTracer
        } else {
            blade_engine::config::RenderBackend::Rasterizer
        };
        let mut engine = blade_engine::Engine::new(
            blade_engine::Presentation::Window(&window),
            &blade_engine::config::Engine {
                shader_path: shader_path.to_string_lossy().into_owned(),
                data_path: data_path.to_string_lossy().into_owned(),
                cache_path: "asset-cache".to_string(),
                time_step: 0.01,
                render_backend,
                // Always on so opponent HP is visible in release playtests.
                gui_enabled: true,
            },
        );

        let lev_config: config::Level = ron::de::from_bytes(
            &fs::read(data_path.join("level.ron")).expect("Unable to open the level config"),
        )
        .expect("Unable to parse the level config");
        engine.set_environment_map(&lev_config.environment);
        engine.set_gravity(lev_config.gravity);
        engine.set_average_luminosity(lev_config.average_luminocity);
        // Rasterizer is the default (lavapipe has no ray-query). Cheerful, flat key + fill.
        engine.set_raster_config(blade_render::RasterConfig {
            light_dir: lev_config.light_dir.into(),
            light_color: lev_config.light_color.into(),
            ambient_color: lev_config.ambient_color.into(),
            ..Default::default()
        });

        let ground_handle = engine.add_object(
            &lev_config.ground,
            blade_engine::Transform::default(),
            blade_engine::DynamicInput::Empty,
        );

        let veh_config: config::Vehicle = ron::de::from_bytes(
            &fs::read(data_path.join("raceFuture.ron")).expect("Unable to open the vehicle config"),
        )
        .expect("Unable to parse the vehicle config");
        let player_body = car_body_arg("--player-car", cars::Body::Muscle);
        let mut player_combat = combat::Combat::default();
        if let Some(hp) = arg_value("--player-hp").and_then(|v| v.parse::<f32>().ok()) {
            player_combat.hp = hp.clamp(0.0, combat::MAX_HP);
        }
        let player_damage = cars::Damage::from_hp(player_combat.hp, combat::MAX_HP);
        let visual_pose = (
            glam::Vec3::from(veh_config.body.visual.pos),
            glam::Vec3::from(veh_config.body.visual.rot),
        );
        // The physics body is invisible; a jointed shell carries the hull mesh.
        let body_config = blade_engine::config::Object {
            name: "vehicle/body".to_string(),
            visuals: vec![],
            colliders: vec![veh_config.body.collider],
            additional_mass: None,
        };
        let spawn_pos = glam::Vec3::from(lev_config.spawn_pos);
        let mut vehicle = Vehicle {
            body_handle: engine.add_object(
                &body_config,
                blade_engine::Transform {
                    position: spawn_pos.into(),
                    ..Default::default()
                },
                blade_engine::DynamicInput::Full,
            ),
            shell: Self::spawn_shell(
                &mut engine,
                spawn_pos,
                player_body,
                player_damage,
                visual_pose,
            ),
            combat: player_combat,
            body: player_body,
            damage: player_damage,
            visual_pose,
            jump_impulse: veh_config.jump_impulse,
            roll_impulse: veh_config.roll_impulse,
            wheels: Vec::new(),
        };
        Self::attach_shell(&mut engine, vehicle.body_handle, vehicle.shell);
        let wheel_config = blade_engine::config::Object {
            name: "vehicle/wheel".to_string(),
            visuals: vec![veh_config.wheel.visual],
            colliders: vec![veh_config.wheel.collider],
            additional_mass: None,
        };
        let suspender_config = blade_engine::config::Object {
            name: "vehicle/suspender".to_string(),
            visuals: vec![],
            colliders: vec![],
            additional_mass: Some(veh_config.suspender),
        };

        //Note: in the vehicle coordinate system X=left, Y=up, Z=forward
        for ac in veh_config.axles {
            for wheel_x in ac.x_wheels {
                let offset = glam::Vec3::new(wheel_x, ac.y, ac.z);
                let rotation = if wheel_x > 0.0 {
                    glam::Quat::from_rotation_y(consts::PI)
                } else {
                    glam::Quat::IDENTITY
                };

                let wheel_handle = engine.add_object(
                    &wheel_config,
                    blade_engine::Transform {
                        position: (spawn_pos + offset).into(),
                        orientation: rotation.into(),
                    },
                    blade_engine::DynamicInput::Full,
                );
                let wheel_angular_freedoms = mint::Vector3 {
                    x: Some(blade_engine::FreedomAxis {
                        limits: None,
                        motor: Some(blade_engine::config::Motor {
                            stiffness: 0.0,
                            damping: veh_config.drive_factor,
                            max_force: 1000.0,
                        }),
                    }),
                    y: None,
                    z: None,
                };

                vehicle.wheels.push(
                    if ac.max_steering_angle > 0.0 || ac.max_suspension_offset > 0.0 {
                        let max_angle = ac.max_steering_angle.to_radians();
                        let suspender_handle = engine.add_object(
                            &suspender_config,
                            blade_engine::Transform {
                                position: (spawn_pos + offset).into(),
                                ..Default::default()
                            },
                            blade_engine::DynamicInput::Full,
                        );

                        let suspension_joint = engine.add_joint(
                            vehicle.body_handle,
                            suspender_handle,
                            blade_engine::JointDesc {
                                parent_anchor: blade_engine::Transform {
                                    position: offset.into(),
                                    ..Default::default()
                                },
                                linear: mint::Vector3 {
                                    x: None,
                                    y: if ac.max_suspension_offset > 0.0 {
                                        Some(blade_engine::FreedomAxis {
                                            limits: Some(0.0..ac.max_suspension_offset),
                                            motor: Some(ac.suspension),
                                        })
                                    } else {
                                        None
                                    },
                                    z: None,
                                },
                                angular: mint::Vector3 {
                                    x: None,
                                    y: if ac.max_steering_angle > 0.0 {
                                        Some(blade_engine::FreedomAxis {
                                            limits: Some(-max_angle..max_angle),
                                            motor: Some(ac.steering),
                                        })
                                    } else {
                                        None
                                    },
                                    z: None,
                                },
                                ..Default::default()
                            },
                        );

                        let wheel_joint = engine.add_joint(
                            suspender_handle,
                            wheel_handle,
                            blade_engine::JointDesc {
                                child_anchor: blade_engine::Transform {
                                    orientation: rotation.into(),
                                    ..Default::default()
                                },
                                angular: wheel_angular_freedoms,
                                ..Default::default()
                            },
                        );

                        let _extra_joint = engine.add_joint(
                            vehicle.body_handle,
                            wheel_handle,
                            blade_engine::JointDesc {
                                linear: blade_engine::FreedomAxis::ALL_FREE,
                                angular: blade_engine::FreedomAxis::ALL_FREE,
                                ..Default::default()
                            },
                        );

                        Wheel {
                            object: wheel_handle,
                            spin_joint: wheel_joint,
                            suspender: Some(suspender_handle),
                            steer_joint: if ac.max_steering_angle > 0.0 {
                                Some(suspension_joint)
                            } else {
                                None
                            },
                        }
                    } else {
                        let wheel_joint = engine.add_joint(
                            vehicle.body_handle,
                            wheel_handle,
                            blade_engine::JointDesc {
                                parent_anchor: blade_engine::Transform {
                                    position: offset.into(),
                                    ..Default::default()
                                },
                                child_anchor: blade_engine::Transform {
                                    orientation: rotation.into(),
                                    ..Default::default()
                                },
                                angular: wheel_angular_freedoms,
                                ..Default::default()
                            },
                        );

                        Wheel {
                            object: wheel_handle,
                            spin_joint: wheel_joint,
                            suspender: None,
                            steer_joint: None,
                        }
                    },
                );
            }
        }

        // Parked opponent ahead of the player (+Z), facing back at them. Empty = parked.
        let opponent_body = car_body_arg("--opponent-car", cars::Body::Van);
        let mut combat = combat::Combat::default();
        if let Some(hp) = arg_value("--opponent-hp").and_then(|v| v.parse::<f32>().ok()) {
            combat.hp = hp.clamp(0.0, OPPONENT_MAX_HP);
        }
        let opponent_damage = cars::Damage::from_hp(combat.hp, OPPONENT_MAX_HP);
        let opponent_pos = glam::Vec3::from(OPPONENT_SPAWN);
        let opponent_handle = engine.add_object(
            &opponent_object_config(opponent_body, opponent_damage),
            opponent_transform(),
            blade_engine::DynamicInput::Empty,
        );
        let opponent = Opponent {
            handle: opponent_handle,
            combat,
            body: opponent_body,
            damage: opponent_damage,
        };
        log::info!(
            "Spawned parked opponent at {:?} with {OPPONENT_MAX_HP} HP",
            opponent_pos
        );

        let egui_context = egui::Context::default();
        let egui_viewport_id = egui_context.viewport_id();
        let egui_state =
            egui_winit::State::new(egui_context, egui_viewport_id, &window, None, None, None);

        let smoke =
            std::env::var_os("SCREECH_SMOKE").is_some() || std::env::args().any(|a| a == "--smoke");

        let charge_pad_visual = Some(Self::spawn_charge_pad(&mut engine));
        let mut arsenal = weapons::Arsenal::default();
        if let Some(kind) = arg_value("--weapon").and_then(|v| weapons::WeaponKind::parse(&v)) {
            arsenal.select(kind);
        }
        let pickups = weapons::default_arena_pickups()
            .into_iter()
            .map(|pickup| {
                let visual = Some(Self::spawn_pickup_visual(&mut engine, &pickup));
                PickupSlot { pickup, visual }
            })
            .collect();
        let mut props = props::default_arena_props();
        for prop in &mut props {
            prop.spawn_intact(&mut engine);
        }
        let lamps = lamps::Lamps::load(&mut engine, &data_path);
        log::info!("City lamps: {}", lamps.count());
        let vfx = vfx::Vfx::new(&mut engine);

        Self {
            engine,
            last_physics_update: time::Instant::now(),
            last_camera_update: time::Instant::now(),
            last_camera_base_quat: Default::default(),
            is_paused: false,
            window,
            egui_state,
            egui_viewport_id,
            _ground_handle: ground_handle,
            vehicle,
            opponent,
            projectiles: Vec::new(),
            arsenal,
            pickups,
            props,
            charge: combat::ChargePad::default(),
            charge_pad_visual,
            lamps,
            vfx,
            spring_cam: camera::SpringCamera::default(),
            steer_input: 0.0,
            ram_cooldown: 0.0,
            cam_config,
            spawn_pos,
            smoke_frames_left: smoke.then_some(SMOKE_FRAMES),
            screenshot_frames_left: if smoke {
                None
            } else {
                screenshot.as_ref().map(|_| SCREENSHOT_FRAMES)
            },
            screenshot_mode: screenshot.is_some() && !smoke,
            screenshot_camera: screenshot.as_ref().and_then(|req| {
                camera_override().or_else(|| req.official.then(official_screenshot_camera))
            }),
            demo_action: arg_value("--demo-action"),
        }
    }

    fn spawn_shell(
        engine: &mut blade_engine::Engine,
        position: glam::Vec3,
        body: cars::Body,
        damage: cars::Damage,
        visual_pose: (glam::Vec3, glam::Vec3),
    ) -> blade_engine::ObjectHandle {
        let config = blade_engine::config::Object {
            name: "vehicle/shell".to_string(),
            visuals: vec![blade_engine::config::Visual {
                model: cars::model_name(body, cars::Team::Blue, damage),
                pos: visual_pose.0.into(),
                rot: visual_pose.1.into(),
                ..Default::default()
            }],
            colliders: vec![],
            // Nearly massless so the shell cannot disturb the vehicle dynamics.
            additional_mass: Some(blade_engine::config::AdditionalMass {
                density: 0.01,
                shape: blade_engine::config::Shape::Ball { radius: 0.1 },
            }),
        };
        engine.add_object(
            &config,
            blade_engine::Transform {
                position: position.into(),
                ..Default::default()
            },
            blade_engine::DynamicInput::Full,
        )
    }

    fn attach_shell(
        engine: &mut blade_engine::Engine,
        body: blade_engine::ObjectHandle,
        shell: blade_engine::ObjectHandle,
    ) {
        engine.add_joint(
            body,
            shell,
            blade_engine::JointDesc {
                is_hard: true,
                ..Default::default()
            },
        );
    }

    /// Swap the player's hull mesh to a new damage state, keeping the pose.
    fn set_player_damage(&mut self, damage: cars::Damage) {
        if damage == self.vehicle.damage {
            return;
        }
        let pose = self.engine.get_object_transform(
            self.vehicle.body_handle,
            blade_engine::Prediction::LastKnown,
        );
        self.engine.remove_object(self.vehicle.shell);
        let shell = Self::spawn_shell(
            &mut self.engine,
            glam::Vec3::from(pose.position),
            self.vehicle.body,
            damage,
            self.vehicle.visual_pose,
        );
        self.engine.teleport_object(shell, pose);
        Self::attach_shell(&mut self.engine, self.vehicle.body_handle, shell);
        self.vehicle.shell = shell;
        self.vehicle.damage = damage;
        log::info!("Player damage state: {damage:?}");
    }

    fn set_velocity(&mut self, velocity: f32) {
        self.engine.wake_up(self.vehicle.body_handle);
        self.update_time();
        let velocity = self.vehicle.combat.control_input(velocity);
        for wheel in self.vehicle.wheels.iter() {
            self.engine.set_joint_motor(
                wheel.spin_joint,
                blade_engine::JointAxis::AngularX,
                0.0,
                velocity,
            );
        }
    }

    fn set_steering(&mut self, angle_rad: f32) {
        self.update_time();
        let angle_rad = self.vehicle.combat.control_input(angle_rad);
        self.steer_input = angle_rad;
        for wheel in self.vehicle.wheels.iter() {
            if let Some(handle) = wheel.steer_joint {
                self.engine.set_joint_motor(
                    handle,
                    blade_engine::JointAxis::AngularY,
                    angle_rad,
                    0.0,
                );
            }
        }
    }

    fn teleport_object_rel(&mut self, handle: blade_engine::ObjectHandle, isometry: &Isometry) {
        let prev_transform = self
            .engine
            .get_object_transform(handle, blade_engine::Prediction::LastKnown);
        let next = isometry.clone() * Isometry::from(prev_transform);
        self.engine.teleport_object(handle, next.to_blade());
    }

    fn teleport(&mut self, position: glam::Vec3) {
        let old_transform = self.engine.get_object_transform(
            self.vehicle.body_handle,
            blade_engine::Prediction::LastKnown,
        );
        let old_isometry_inv = Isometry::from(old_transform).inverse();
        let new_transform = blade_engine::Transform {
            position: position.into(),
            ..Default::default()
        };
        self.engine
            .teleport_object(self.vehicle.body_handle, new_transform.clone());

        let relative = Isometry::from(new_transform) * old_isometry_inv;
        let wheels = mem::take(&mut self.vehicle.wheels);
        for wheel in wheels.iter() {
            if let Some(suspender) = wheel.suspender {
                self.teleport_object_rel(suspender, &relative);
            }
            self.teleport_object_rel(wheel.object, &relative);
        }
        self.vehicle.wheels = wheels;
        self.teleport_object_rel(self.vehicle.shell, &relative);
    }

    fn spawn_pickup_visual(
        engine: &mut blade_engine::Engine,
        pickup: &weapons::ArenaPickup,
    ) -> blade_engine::ObjectHandle {
        let config = blade_engine::config::Object {
            name: format!("pickup/{}", pickup.kind.model_name()),
            visuals: vec![blade_engine::config::Visual {
                model: pickup.kind.model_name().to_string(),
                ..Default::default()
            }],
            colliders: Vec::new(),
            additional_mass: None,
        };
        engine.add_object(
            &config,
            blade_engine::Transform {
                position: pickup.position.into(),
                ..Default::default()
            },
            blade_engine::DynamicInput::Empty,
        )
    }

    fn sync_player_damage(&mut self) {
        let damage = cars::Damage::from_hp(self.vehicle.combat.hp, combat::MAX_HP);
        self.set_player_damage(damage);
    }

    fn update_pickups(&mut self, dt: f32) {
        let car = self.engine.get_object_transform(
            self.vehicle.body_handle,
            blade_engine::Prediction::LastKnown,
        );
        let car_pos = glam::Vec3::from(car.position);
        let mut healed = false;
        for slot in &mut self.pickups {
            if slot.pickup.tick(dt) && slot.visual.is_none() {
                slot.visual = Some(Self::spawn_pickup_visual(&mut self.engine, &slot.pickup));
            }
            if slot
                .pickup
                .collect_for(car_pos, &mut self.arsenal, &mut self.vehicle.combat)
            {
                if let Some(handle) = slot.visual.take() {
                    self.engine.remove_object(handle);
                }
                match slot.pickup.kind {
                    weapons::PickupKind::SeekerAmmo(n) => {
                        let added = self.arsenal.add_ammo(weapons::WeaponKind::Seeker, n);
                        log::info!(
                            "Collected Seeker crate (+{added}, total {})",
                            self.arsenal.seeker_ammo
                        );
                    }
                    weapons::PickupKind::ShrapnelAmmo(n) => {
                        let added = self.arsenal.add_ammo(weapons::WeaponKind::Shrapnel, n);
                        log::info!(
                            "Collected Shrapnel drum (+{added}, total {})",
                            self.arsenal.shrapnel_ammo
                        );
                    }
                    weapons::PickupKind::Repair(hp) => {
                        self.vehicle.combat.heal(hp);
                        healed = true;
                        log::info!(
                            "Collected Repair kit (+{hp:.0} HP, now {:.0})",
                            self.vehicle.combat.hp
                        );
                    }
                }
            }
        }
        if healed {
            self.sync_player_damage();
        }
    }

    fn spawn_charge_pad(engine: &mut blade_engine::Engine) -> blade_engine::ObjectHandle {
        let config = blade_engine::config::Object {
            name: "charge-pad".to_string(),
            visuals: vec![blade_engine::config::Visual {
                model: "charge-pad.gltf".to_string(),
                ..Default::default()
            }],
            colliders: Vec::new(),
            additional_mass: None,
        };
        engine.add_object(
            &config,
            blade_engine::Transform {
                position: CHARGE_PAD.into(),
                ..Default::default()
            },
            blade_engine::DynamicInput::Empty,
        )
    }

    fn update_charge_pad(&mut self) {
        if self.opponent.combat.destroyed() || !self.vehicle.combat.can_control() {
            return;
        }
        let car = self.engine.get_object_transform(
            self.vehicle.body_handle,
            blade_engine::Prediction::LastKnown,
        );
        let car = glam::Vec3::from(car.position);
        let offset = car - glam::Vec3::from(CHARGE_PAD);
        if self.charge.collect(offset.x, offset.y, offset.z) {
            if let Some(handle) = self.charge_pad_visual.take() {
                self.engine.remove_object(handle);
            }
            log::info!("Overcharge collected: the next projectile deals double damage");
        }
    }

    fn restart_arena(&mut self) {
        self.set_velocity(0.0);
        self.set_steering(0.0);
        for projectile in self.projectiles.drain(..) {
            self.engine.remove_object(projectile.handle);
        }
        self.vfx.clear_debris(&mut self.engine);
        for prop in &mut self.props {
            prop.reset(&mut self.engine);
        }
        self.ram_cooldown = 0.0;
        self.engine.drain_contacts().for_each(drop);
        self.opponent.combat.reset();
        self.vehicle.combat.reset();
        self.arsenal.reset();
        for slot in &mut self.pickups {
            slot.pickup.reset();
            if slot.visual.is_none() {
                slot.visual = Some(Self::spawn_pickup_visual(&mut self.engine, &slot.pickup));
            }
        }
        self.charge = combat::ChargePad::default();
        if self.charge_pad_visual.is_none() {
            self.charge_pad_visual = Some(Self::spawn_charge_pad(&mut self.engine));
        }
        self.sync_opponent_damage();
        self.sync_player_damage();
        self.teleport(self.spawn_pos);
        self.is_paused = false;
        self.last_camera_base_quat = glam::Quat::IDENTITY;
        self.spring_cam.snap(self.spawn_pos);
        self.last_physics_update = time::Instant::now();
        self.last_camera_update = self.last_physics_update;
        log::info!("Arena restarted: opponent HP {OPPONENT_MAX_HP}/{OPPONENT_MAX_HP}");
    }

    fn spawn_shot(
        &mut self,
        kind: weapons::WeaponKind,
        spawn_pos: glam::Vec3,
        dir: glam::Vec3,
        damage: f32,
        inherit_vel: glam::Vec3,
    ) {
        let (speed, lifetime) = match kind {
            weapons::WeaponKind::Cannon => (PROJECTILE_SPEED, PROJECTILE_LIFETIME),
            weapons::WeaponKind::Seeker => (weapons::SEEKER_SPEED, weapons::SEEKER_LIFETIME),
            weapons::WeaponKind::Shrapnel => (weapons::SHRAPNEL_SPEED, weapons::SHRAPNEL_LIFETIME),
        };
        let dir = dir.normalize_or(glam::Vec3::Z);
        let orientation = glam::Quat::from_rotation_arc(glam::Vec3::Z, dir);
        let handle = self.engine.add_object(
            &projectile_object_config(kind),
            blade_engine::Transform {
                position: spawn_pos.into(),
                orientation: orientation.into(),
            },
            blade_engine::DynamicInput::Full,
        );
        self.engine.set_ccd_enabled(handle, true);
        if kind == weapons::WeaponKind::Cannon {
            self.engine.set_color_tint(handle, [1.0, 0.35, 0.05, 1.0]);
        }
        let velocity = inherit_vel + dir * speed;
        self.engine
            .set_velocity(handle, velocity.into(), [0.0; 3].into());
        self.projectiles.push(Projectile {
            handle,
            kind,
            age: 0.0,
            lifetime,
            damage,
        });
    }

    fn fire_projectile(&mut self) {
        if !self.vehicle.combat.can_control() {
            return;
        }
        let transform = self.engine.get_object_transform(
            self.vehicle.body_handle,
            blade_engine::Prediction::LastKnown,
        );
        let orientation = glam::Quat::from(transform.orientation);
        // Vehicle local: X=left, Y=up, Z=forward
        let forward = orientation * glam::Vec3::Z;
        let up = orientation * glam::Vec3::Y;
        let origin = glam::Vec3::from(transform.position) + up * 0.45;
        let (car_lin, _) = self.engine.get_velocity(self.vehicle.body_handle);
        let inherit = glam::Vec3::from(car_lin);

        let kind = self.arsenal.consume_for_fire();
        let mult = self.charge.next_multiplier();
        let damage = kind.base_damage() * mult;

        match kind {
            weapons::WeaponKind::Cannon => {
                self.spawn_shot(kind, origin + forward * 2.2, forward, damage, inherit);
            }
            weapons::WeaponKind::Seeker => {
                self.spawn_shot(
                    kind,
                    origin + forward * 2.4 + up * 0.2,
                    forward,
                    damage,
                    inherit,
                );
            }
            weapons::WeaponKind::Shrapnel => {
                let dirs = weapons::shrapnel_spread_dirs(
                    forward,
                    up,
                    weapons::SHRAPNEL_PELLETS,
                    weapons::SHRAPNEL_HALF_SPREAD_RAD,
                );
                for dir in dirs {
                    self.spawn_shot(kind, origin + dir * 2.2, dir, damage, inherit);
                }
            }
        }
        if kind != weapons::WeaponKind::Cannon {
            self.vfx
                .hit_sparks(&mut self.engine, origin + forward * 2.1, 14);
            self.spring_cam.add_shake(0.18);
        } else {
            self.spring_cam.add_shake(0.06);
        }
        log::info!("Fired {} (mult={mult:.0}x)", kind.label());
    }

    /// Spawn a Cannon projectile aimed at a world-space point (used by smoke / testing).
    fn fire_projectile_toward(&mut self, target: glam::Vec3) {
        if !self.vehicle.combat.can_control() {
            return;
        }
        let transform = self.engine.get_object_transform(
            self.vehicle.body_handle,
            blade_engine::Prediction::LastKnown,
        );
        let origin = glam::Vec3::from(transform.position) + glam::Vec3::Y * 0.45;
        let dir = (target - origin).normalize_or(glam::Vec3::Z);
        let (car_lin, _) = self.engine.get_velocity(self.vehicle.body_handle);
        self.spawn_shot(
            weapons::WeaponKind::Cannon,
            origin + dir * 2.2,
            dir,
            PROJECTILE_DAMAGE,
            glam::Vec3::from(car_lin),
        );
        log::info!("Fired projectile toward {:?}", target);
    }

    fn apply_player_damage(&mut self, amount: f32) {
        if self.vehicle.combat.destroyed() || amount <= 0.0 {
            return;
        }
        let prev = self.vehicle.damage;
        self.vehicle.combat.damage(amount);
        self.sync_player_damage();
        let pos = glam::Vec3::from(
            self.engine
                .get_object_transform(
                    self.vehicle.body_handle,
                    blade_engine::Prediction::LastKnown,
                )
                .position,
        );
        if self.vehicle.damage != prev || self.vehicle.combat.destroyed() {
            self.vfx.spawn_debris(&mut self.engine, pos, 4);
            if self.vehicle.combat.destroyed() {
                self.vfx.explosion(&mut self.engine, pos);
            }
        }
        if self.vehicle.combat.destroyed() {
            self.stop_player_motors();
        }
        log::info!(
            "Player HP: {:.0}/{:.0}",
            self.vehicle.combat.hp,
            combat::MAX_HP
        );
    }

    /// Cut drive and steering without advancing time (called from within an update).
    fn stop_player_motors(&mut self) {
        self.steer_input = 0.0;
        for wheel in &self.vehicle.wheels {
            self.engine.set_joint_motor(
                wheel.spin_joint,
                blade_engine::JointAxis::AngularX,
                0.0,
                0.0,
            );
            if let Some(handle) = wheel.steer_joint {
                self.engine
                    .set_joint_motor(handle, blade_engine::JointAxis::AngularY, 0.0, 0.0);
            }
        }
    }

    fn apply_opponent_damage(&mut self, amount: f32) {
        if self.opponent.combat.destroyed() || amount <= 0.0 {
            return;
        }
        let prev = self.opponent.damage;
        self.opponent.combat.damage(amount);
        log::info!(
            "Opponent HP: {:.0}/{:.0}",
            self.opponent.combat.hp,
            OPPONENT_MAX_HP
        );
        self.sync_opponent_damage();
        let pos = glam::Vec3::from(
            self.engine
                .get_object_transform(self.opponent.handle, blade_engine::Prediction::LastKnown)
                .position,
        );
        if self.opponent.combat.destroyed() {
            self.vfx.explosion(&mut self.engine, pos);
            self.vfx.spawn_debris(&mut self.engine, pos, 6);
            log::info!("Opponent destroyed");
        } else if self.opponent.damage != prev {
            self.vfx.spawn_debris(&mut self.engine, pos, 3);
        }
    }

    /// Swap the parked opponent's mesh to match its HP (clean, dented or wrecked).
    fn sync_opponent_damage(&mut self) {
        let damage = cars::Damage::from_hp(self.opponent.combat.hp, OPPONENT_MAX_HP);
        if damage == self.opponent.damage {
            return;
        }
        self.engine.remove_object(self.opponent.handle);
        self.opponent.handle = self.engine.add_object(
            &opponent_object_config(self.opponent.body, damage),
            opponent_transform(),
            blade_engine::DynamicInput::Empty,
        );
        self.opponent.damage = damage;
        log::info!("Opponent damage state: {damage:?}");
    }

    fn update_projectiles(&mut self, dt: f32) {
        let opponent_alive_now = !self.opponent.combat.destroyed();
        let target_pos = glam::Vec3::from(
            self.engine
                .get_object_transform(self.opponent.handle, blade_engine::Prediction::LastKnown)
                .position,
        );
        for projectile in self.projectiles.iter_mut() {
            projectile.age += dt;
            if projectile.kind == weapons::WeaponKind::Seeker {
                let pose = self
                    .engine
                    .get_object_transform(projectile.handle, blade_engine::Prediction::LastKnown);
                let pos = glam::Vec3::from(pose.position);
                let back = glam::Quat::from(pose.orientation) * -glam::Vec3::Z;
                self.vfx.rocket_trail(&mut self.engine, pos + back * 0.55);
                if opponent_alive_now {
                    let (lin, _) = self.engine.get_velocity(projectile.handle);
                    let next_vel = weapons::steer_homing(
                        glam::Vec3::from(lin),
                        target_pos - pos,
                        weapons::SEEKER_SPEED,
                        weapons::SEEKER_TURN_RATE,
                        dt,
                    );
                    let dir = next_vel.normalize_or(glam::Vec3::Z);
                    let rot = glam::Quat::from_rotation_arc(glam::Vec3::Z, dir);
                    self.engine.teleport_object(
                        projectile.handle,
                        blade_engine::Transform {
                            position: pose.position,
                            orientation: rot.into(),
                        },
                    );
                    // Teleporting zeroes velocity, so apply the new heading afterwards.
                    self.engine
                        .set_velocity(projectile.handle, next_vel.into(), [0.0; 3].into());
                }
            }
        }

        // Collect projectile handles involved in a contact after the grace window.
        // Hitting the parked opponent applies damage; ground/walls/other bodies
        // also despawn the shot.
        let mut hit: Vec<blade_engine::ObjectHandle> = Vec::new();
        let mut damaged_by: Vec<blade_engine::ObjectHandle> = Vec::new();
        let mut smashed_props: Vec<usize> = Vec::new();
        let mut rammed = false;
        let player_handle = self.vehicle.body_handle;
        let opponent_handle = self.opponent.handle;
        let opponent_alive = !self.opponent.combat.destroyed();
        for contact in self.engine.drain_contacts() {
            let pair = [contact.object_a, contact.object_b];
            if (pair[0] == player_handle && pair[1] == opponent_handle)
                || (pair[1] == player_handle && pair[0] == opponent_handle)
            {
                rammed = true;
                continue;
            }
            // Check if player car or any projectile hit a destructible prop.
            if let Some((idx, prop_h)) = self.props.iter().enumerate().find_map(|(i, p)| {
                p.handle
                    .filter(|&h| h == pair[0] || h == pair[1])
                    .map(|h| (i, h))
            }) {
                let other = if pair[0] == prop_h { pair[1] } else { pair[0] };
                let hit_by_player =
                    other == player_handle || self.vehicle.wheels.iter().any(|w| w.object == other);
                let hit_by_proj = self.projectiles.iter().any(|p| p.handle == other);
                if hit_by_player || hit_by_proj {
                    smashed_props.push(idx);
                    if hit_by_proj {
                        hit.push(other);
                    }
                    continue;
                }
            }
            let Some(&proj) = pair
                .iter()
                .find(|h| self.projectiles.iter().any(|p| p.handle == **h))
            else {
                continue;
            };
            let Some(p) = self.projectiles.iter().find(|p| p.handle == proj) else {
                continue;
            };
            let other = if pair[0] == proj { pair[1] } else { pair[0] };
            let hits_opponent = opponent_alive && other == opponent_handle;
            // Grace avoids despawning on the chassis; opponent hits still count.
            if p.age < PROJECTILE_GRACE && !hits_opponent {
                continue;
            }
            hit.push(proj);
            if hits_opponent {
                damaged_by.push(proj);
            }
        }
        hit.sort_unstable();
        hit.dedup();
        damaged_by.sort_unstable();
        damaged_by.dedup();

        smashed_props.sort_unstable();
        smashed_props.dedup();
        for idx in smashed_props {
            if self.props[idx].smash(&mut self.engine, &mut self.vfx) {
                self.spring_cam.add_shake(0.22);
            }
        }

        if !damaged_by.is_empty() {
            // One damage tick per projectile that connected this frame.
            let damage = self
                .projectiles
                .iter()
                .filter(|p| damaged_by.binary_search(&p.handle).is_ok())
                .map(|p| p.damage)
                .sum();
            self.apply_opponent_damage(damage);
        }

        let mut i = 0;
        while i < self.projectiles.len() {
            let p = &self.projectiles[i];
            let expired = p.age >= p.lifetime;
            let collided = hit.contains(&p.handle);
            if expired || collided {
                let removed = self.projectiles.swap_remove(i);
                if collided {
                    let hit_pos = glam::Vec3::from(
                        self.engine
                            .get_object_transform(
                                removed.handle,
                                blade_engine::Prediction::LastKnown,
                            )
                            .position,
                    );
                    if removed.kind == weapons::WeaponKind::Seeker {
                        self.vfx.explosion(&mut self.engine, hit_pos);
                    } else {
                        self.vfx.hit_sparks(&mut self.engine, hit_pos, 26);
                    }
                }
                self.engine.remove_object(removed.handle);
            } else {
                i += 1;
            }
        }

        if self.ram_cooldown > 0.0 {
            self.ram_cooldown = (self.ram_cooldown - dt).max(0.0);
        }
        if rammed && self.ram_cooldown <= 0.0 {
            let (player_vel, _) = self.engine.get_velocity(player_handle);
            let rel_speed = glam::Vec3::from(player_vel).length();
            let dmg = vfx::ram_damage(rel_speed);
            if dmg > 0.0 {
                self.ram_cooldown = 0.65;
                let p_pos = glam::Vec3::from(
                    self.engine
                        .get_object_transform(player_handle, blade_engine::Prediction::LastKnown)
                        .position,
                );
                let o_pos = glam::Vec3::from(
                    self.engine
                        .get_object_transform(opponent_handle, blade_engine::Prediction::LastKnown)
                        .position,
                );
                let mid = (p_pos + o_pos) * 0.5 + glam::Vec3::Y * 0.4;
                self.vfx.hit_sparks(&mut self.engine, mid, 36);
                self.vfx.spawn_debris(&mut self.engine, mid, 3);
                self.spring_cam.add_shake(0.45);
                self.apply_opponent_damage(dmg);
                self.apply_player_damage(dmg * 0.5);
            }
        }
    }

    fn update_time(&mut self) {
        let engine_dt = self.last_physics_update.elapsed().as_secs_f32();
        self.last_physics_update = time::Instant::now();
        if !self.is_paused {
            //self.align_wheels();
            self.engine.update(engine_dt);
            self.update_projectiles(engine_dt);
            self.update_charge_pad();
            self.update_pickups(engine_dt);
            if self.vehicle.combat.can_control() && self.steer_input.abs() > 0.05 {
                let pose = self.engine.get_object_transform(
                    self.vehicle.body_handle,
                    blade_engine::Prediction::LastKnown,
                );
                let forward = glam::Quat::from(pose.orientation) * glam::Vec3::Z;
                let (lin, _) = self.engine.get_velocity(self.vehicle.body_handle);
                let fwd_speed = glam::Vec3::from(lin).dot(forward);
                let roll = camera::corner_roll_impulse(self.steer_input, fwd_speed, engine_dt);
                if roll.abs() > 1e-4 {
                    self.engine
                        .apply_angular_impulse(self.vehicle.body_handle, (roll * forward).into());
                }
            }
            let player_pos = glam::Vec3::from(
                self.engine
                    .get_object_transform(
                        self.vehicle.body_handle,
                        blade_engine::Prediction::LastKnown,
                    )
                    .position,
            );
            let opp_pos = glam::Vec3::from(
                self.engine
                    .get_object_transform(self.opponent.handle, blade_engine::Prediction::LastKnown)
                    .position,
            );
            self.vfx.update(
                &mut self.engine,
                engine_dt,
                &[
                    (player_pos, self.vehicle.damage),
                    (opp_pos, self.opponent.damage),
                ],
            );
        }
        let focus = self.engine.get_object_transform(
            self.vehicle.body_handle,
            blade_engine::Prediction::LastKnown,
        );
        self.lamps
            .update(&mut self.engine, glam::Vec3::from(focus.position));
    }

    fn on_event(
        &mut self,
        event: &winit::event::WindowEvent,
    ) -> Result<winit::event_loop::ControlFlow, QuitEvent> {
        let response = self.egui_state.on_window_event(&self.window, event);
        if response.repaint {
            self.window.request_redraw();
        }
        // Key releases and focus loss must stop the motors even when a HUD
        // widget consumes input. Otherwise alt-tabbing can leave throttle held.
        if matches!(event, winit::event::WindowEvent::Focused(false)) {
            self.set_velocity(0.0);
            self.set_steering(0.0);
        }
        let is_release = matches!(
            event,
            winit::event::WindowEvent::KeyboardInput {
                event: winit::event::KeyEvent {
                    state: winit::event::ElementState::Released,
                    ..
                },
                ..
            }
        );
        if response.consumed && !is_release {
            return Ok(winit::event_loop::ControlFlow::Poll);
        }

        match *event {
            winit::event::WindowEvent::KeyboardInput {
                event:
                    winit::event::KeyEvent {
                        physical_key: winit::keyboard::PhysicalKey::Code(key_code),
                        state: winit::event::ElementState::Pressed,
                        ..
                    },
                ..
            } => match key_code {
                winit::keyboard::KeyCode::Escape => {
                    return Err(QuitEvent);
                }
                winit::keyboard::KeyCode::KeyR => {
                    self.restart_arena();
                }
                _ if !self.vehicle.combat.can_control() => {}
                winit::keyboard::KeyCode::ArrowUp | winit::keyboard::KeyCode::KeyW => {
                    self.set_velocity(100.0);
                }
                winit::keyboard::KeyCode::ArrowDown | winit::keyboard::KeyCode::KeyS => {
                    self.set_velocity(-20.0);
                }
                winit::keyboard::KeyCode::ArrowLeft | winit::keyboard::KeyCode::KeyA => {
                    self.set_steering(1.0);
                }
                winit::keyboard::KeyCode::ArrowRight | winit::keyboard::KeyCode::KeyD => {
                    self.set_steering(-1.0);
                }
                winit::keyboard::KeyCode::Comma => {
                    let transform = self.engine.get_object_transform(
                        self.vehicle.body_handle,
                        blade_engine::Prediction::LastKnown,
                    );
                    let forward = glam::Quat::from(transform.orientation) * glam::Vec3::Z;
                    self.engine.apply_angular_impulse(
                        self.vehicle.body_handle,
                        (-self.vehicle.roll_impulse * forward).into(),
                    );
                }
                winit::keyboard::KeyCode::Period => {
                    let transform = self.engine.get_object_transform(
                        self.vehicle.body_handle,
                        blade_engine::Prediction::LastKnown,
                    );
                    let forward = glam::Quat::from(transform.orientation) * glam::Vec3::Z;
                    self.engine.apply_angular_impulse(
                        self.vehicle.body_handle,
                        (self.vehicle.roll_impulse * forward).into(),
                    );
                }
                winit::keyboard::KeyCode::Space => {
                    let transform = self.engine.get_object_transform(
                        self.vehicle.body_handle,
                        blade_engine::Prediction::LastKnown,
                    );
                    let mut up = glam::Quat::from(transform.orientation) * glam::Vec3::Y;
                    up.y = up.y.abs();
                    self.engine.apply_linear_impulse(
                        self.vehicle.body_handle,
                        (self.vehicle.jump_impulse * up).into(),
                    );
                }

                winit::keyboard::KeyCode::KeyF => {
                    self.fire_projectile();
                }
                winit::keyboard::KeyCode::Digit1 => {
                    self.arsenal.select(weapons::WeaponKind::Cannon);
                }
                winit::keyboard::KeyCode::Digit2 => {
                    self.arsenal.select(weapons::WeaponKind::Seeker);
                }
                winit::keyboard::KeyCode::Digit3 => {
                    self.arsenal.select(weapons::WeaponKind::Shrapnel);
                }
                winit::keyboard::KeyCode::KeyQ | winit::keyboard::KeyCode::Tab => {
                    self.arsenal.cycle(1);
                }
                winit::keyboard::KeyCode::KeyE => {
                    self.arsenal.cycle(-1);
                }
                winit::keyboard::KeyCode::KeyP => {
                    self.vehicle.combat.hp = match self.vehicle.damage {
                        cars::Damage::Clean => 60.0,
                        cars::Damage::Dented => 20.0,
                        cars::Damage::Wrecked => combat::MAX_HP,
                    };
                    self.sync_player_damage();
                }
                _ => {}
            },
            winit::event::WindowEvent::KeyboardInput {
                event:
                    winit::event::KeyEvent {
                        physical_key: winit::keyboard::PhysicalKey::Code(key_code),
                        state: winit::event::ElementState::Released,
                        ..
                    },
                ..
            } => match key_code {
                winit::keyboard::KeyCode::ArrowUp
                | winit::keyboard::KeyCode::KeyW
                | winit::keyboard::KeyCode::ArrowDown
                | winit::keyboard::KeyCode::KeyS => {
                    self.set_velocity(0.0);
                }
                winit::keyboard::KeyCode::ArrowLeft
                | winit::keyboard::KeyCode::KeyA
                | winit::keyboard::KeyCode::ArrowRight
                | winit::keyboard::KeyCode::KeyD => {
                    self.set_steering(0.0);
                }
                _ => {}
            },
            winit::event::WindowEvent::CloseRequested => {
                return Err(QuitEvent);
            }
            winit::event::WindowEvent::RedrawRequested => {
                // Smoke: fire at the parked opponent so contact/damage is exercised.
                if let Some(left) = self.smoke_frames_left {
                    if left == SMOKE_FRAMES.saturating_sub(5) {
                        if matches!(
                            self.demo_action.as_deref(),
                            Some("seeker" | "shrapnel" | "cannon")
                        ) {
                            let kind = self
                                .demo_action
                                .as_deref()
                                .and_then(weapons::WeaponKind::parse)
                                .unwrap();
                            self.arsenal.select(kind);
                            self.fire_projectile();
                        } else {
                            let aim = glam::Vec3::from(OPPONENT_SPAWN);
                            self.fire_projectile_toward(aim);
                        }
                    }
                    // The default smoke run also fires a Seeker after the cannon,
                    // so existing CI covers homing without changing the workflow.
                    if left == SMOKE_FRAMES / 2 && self.demo_action.is_none() {
                        let selected = self.arsenal.selected;
                        assert_eq!(
                            self.opponent.combat.hp,
                            OPPONENT_MAX_HP - PROJECTILE_DAMAGE,
                            "Smoke cannon check failed"
                        );
                        self.arsenal.select(weapons::WeaponKind::Seeker);
                        self.fire_projectile();
                        self.arsenal.select(selected);
                    }
                    if left == 1 {
                        log::info!(
                            "Smoke opponent HP: {:.0}/{} destroyed={}",
                            self.opponent.combat.hp,
                            OPPONENT_MAX_HP as u32,
                            self.opponent.combat.destroyed()
                        );
                        if self.demo_action.is_none() {
                            let expected =
                                OPPONENT_MAX_HP - PROJECTILE_DAMAGE - weapons::SEEKER_DAMAGE;
                            assert_eq!(
                                self.opponent.combat.hp, expected,
                                "Smoke check failed: cannon and Seeker must both damage the opponent"
                            );
                        }
                        if let Some(expected) =
                            self.demo_action.as_deref().and_then(smoke_expected_damage)
                        {
                            let dealt = OPPONENT_MAX_HP - self.opponent.combat.hp;
                            assert!(
                                dealt >= expected,
                                "Smoke weapon check failed: {:?}, dealt {dealt} damage, expected at least {expected}",
                                self.demo_action
                            );
                        }
                    }
                }

                let wait = self.on_draw();

                if let Some(left) = self.smoke_frames_left.as_mut() {
                    *left = left.saturating_sub(1);
                    if *left == 0 {
                        log::info!("Smoke complete — exiting cleanly");
                        return Err(QuitEvent);
                    }
                }
                if let Some(left) = self.screenshot_frames_left
                    && let Some(action) = self.demo_action.clone()
                {
                    match action.as_str() {
                        "seeker" if left == 26 => {
                            self.arsenal.select(weapons::WeaponKind::Seeker);
                            self.fire_projectile();
                        }
                        "shrapnel" if left == 22 => {
                            self.arsenal.select(weapons::WeaponKind::Shrapnel);
                            self.fire_projectile();
                        }
                        "wreck" if left == 40 => {
                            self.apply_opponent_damage(OPPONENT_MAX_HP);
                        }
                        "prop" if left == 30 => {
                            for idx in [0usize, 1, 4] {
                                if idx < self.props.len() {
                                    self.props[idx].smash(&mut self.engine, &mut self.vfx);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if let Some(left) = self.screenshot_frames_left.as_mut() {
                    *left = left.saturating_sub(1);
                    if *left == 0 {
                        log::info!("Screenshot settle complete — exiting");
                        return Err(QuitEvent);
                    }
                }

                return Ok(
                    if let Some(repaint_after_instant) = std::time::Instant::now().checked_add(wait)
                    {
                        winit::event_loop::ControlFlow::WaitUntil(repaint_after_instant)
                    } else {
                        winit::event_loop::ControlFlow::Wait
                    },
                );
            }
            _ => {}
        }

        Ok(winit::event_loop::ControlFlow::Poll)
    }

    fn hud_frame(&self) -> hud::Frame {
        let transform = self.engine.get_object_transform(
            self.vehicle.body_handle,
            blade_engine::Prediction::LastKnown,
        );
        let pos = glam::Vec3::from(transform.position);
        let forward = glam::Quat::from(transform.orientation) * glam::Vec3::Z;
        let opponent = self
            .engine
            .get_object_transform(self.opponent.handle, blade_engine::Prediction::LastKnown);
        let opponent_pos = glam::Vec3::from(opponent.position);
        let pickups = self
            .pickups
            .iter()
            .filter(|s| s.pickup.available())
            .map(|s| hud::PickupBlip {
                x: s.pickup.position[0],
                z: s.pickup.position[2],
                kind: s.pickup.kind,
            })
            .collect();
        hud::Frame {
            player_x: pos.x,
            player_z: pos.z,
            player_forward_x: forward.x,
            player_forward_z: forward.z,
            player_hp: self.vehicle.combat.hp,
            player_max_hp: combat::MAX_HP,
            opponent_alive: !self.opponent.combat.destroyed(),
            opponent_hp: self.opponent.combat.hp,
            opponent_max_hp: OPPONENT_MAX_HP,
            opponent_x: opponent_pos.x,
            opponent_z: opponent_pos.z,
            charge: self.charge,
            pad_x: CHARGE_PAD[0],
            pad_z: CHARGE_PAD[2],
            landmark_x: 0.0,
            landmark_z: 16.5,
            weapon: self.arsenal.selected,
            weapon_ammo: self.arsenal.ammo(self.arsenal.selected),
            seeker_ammo: self.arsenal.seeker_ammo,
            shrapnel_ammo: self.arsenal.shrapnel_ammo,
            pickups,
        }
    }

    fn populate_combat_hud(&mut self, ui: &mut egui::Ui) {
        ui.heading("SCREECH");
        if self.opponent.combat.destroyed() {
            ui.colored_label(egui::Color32::LIGHT_GREEN, "TARGET DESTROYED");
            ui.label("Arena cleared. Restart for another round.");
        } else {
            ui.label("Destroy the parked opponent ahead.");
            if self.charge.armed() {
                ui.colored_label(
                    egui::Color32::LIGHT_BLUE,
                    "OVERCHARGE READY: next shot deals 50",
                );
            } else if self.charge.available() {
                ui.label("Drive over the cyan pad left of the target for a double-damage shot.");
            } else {
                ui.label("Overcharge spent. Standard shots deal 25.");
            }
            let fraction = self.opponent.combat.hp / OPPONENT_MAX_HP;
            ui.add(egui::ProgressBar::new(fraction).text(format!(
                "Opponent HP: {:.0} / {:.0}",
                self.opponent.combat.hp, OPPONENT_MAX_HP
            )));
        }
        let restart = ui.button("Restart arena [R]");
        if restart.clicked() {
            restart.surrender_focus();
            self.restart_arena();
        }
        ui.label("WASD / arrows: drive and steer");
        ui.label("F: fire   Space: jump   , / .: roll");
        ui.label("R: restart   Esc: quit");
    }

    fn populate_hud(&mut self, ui: &mut egui::Ui) {
        self.populate_combat_hud(ui);
        ui.separator();
        egui::CollapsingHeader::new("Camera")
            .default_open(false)
            .show(ui, |ui| {
                ui.add(
                    egui::Slider::new(&mut self.cam_config.distance, 1.0..=1000.0)
                        .text("Distance")
                        .logarithmic(true),
                );
                ui.horizontal(|ui| {
                    ui.label("Target");
                    ui.add(egui::DragValue::new(&mut self.cam_config.target[1]));
                    ui.add(egui::DragValue::new(&mut self.cam_config.target[2]));
                });
                ui.horizontal(|ui| {
                    let eps = 0.01;
                    ui.label("Angle");
                    ui.add(
                        egui::DragValue::new(&mut self.cam_config.azimuth)
                            .range(-consts::PI..=consts::PI)
                            .speed(0.1),
                    );
                    ui.add(
                        egui::DragValue::new(&mut self.cam_config.altitude)
                            .range(eps..=consts::FRAC_PI_2 - eps)
                            .speed(0.1),
                    );
                });
                ui.add(egui::Slider::new(&mut self.cam_config.fov, 0.5f32..=2.0f32).text("FOV"));
                ui.add(
                    egui::Slider::new(&mut self.cam_config.speed, 0.0..=20.0).text("Follow speed"),
                );
                ui.toggle_value(&mut self.is_paused, "Pause");
            });

        egui::CollapsingHeader::new("Dynamics")
            .default_open(true)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Spawn pos");
                    ui.add(egui::DragValue::new(&mut self.spawn_pos.x));
                    ui.add(egui::DragValue::new(&mut self.spawn_pos.y));
                    ui.add(egui::DragValue::new(&mut self.spawn_pos.z));
                });
                ui.horizontal(|ui| {
                    let recover = ui.button("Recover");
                    if recover.clicked() {
                        recover.surrender_focus();
                        let transform = self.engine.get_object_transform(
                            self.vehicle.body_handle,
                            blade_engine::Prediction::LastKnown,
                        );
                        let pos = glam::Vec3::from(transform.position);
                        let bounds = self.engine.get_object_bounds(self.vehicle.body_handle);
                        self.teleport(pos + glam::Vec3::from(bounds.half) * glam::Vec3::Y);
                    }
                    let respawn = ui.button("Respawn");
                    if respawn.clicked() {
                        respawn.surrender_focus();
                        self.teleport(self.spawn_pos);
                    }
                });
                ui.add(
                    egui::DragValue::new(&mut self.vehicle.jump_impulse).prefix("Jump impulse: "),
                );
                ui.add(
                    egui::DragValue::new(&mut self.vehicle.roll_impulse).prefix("Roll impulse: "),
                );
            });

        self.engine.populate_hud(ui);
    }

    fn on_draw(&mut self) -> time::Duration {
        self.update_time();

        let raw_input = self.egui_state.take_egui_input(&self.window);
        let egui_context = self.egui_state.egui_ctx().clone();
        let screenshot_mode = self.screenshot_mode;
        let hud_frame = self.hud_frame();
        let egui_output = egui_context.run_ui(raw_input, |egui_ctx| {
            if !screenshot_mode {
                let frame = egui::Frame::side_top_panel(&egui_ctx.global_style())
                    .fill(egui::Color32::from_gray(24));
                egui::Panel::right("engine")
                    .frame(frame)
                    .show_inside(egui_ctx, |ui| self.populate_hud(ui));
            }
            // Draw into the remaining arena view so the debug panel does not
            // cover the radar or the weapon / turbo readouts.
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show_inside(egui_ctx, |ui| {
                    hud::draw(ui, &hud_frame);
                });
        });

        self.egui_state
            .handle_platform_output(&self.window, egui_output.platform_output);

        let camera = {
            let veh_transform = self.engine.get_object_transform(
                self.vehicle.body_handle,
                blade_engine::Prediction::IntegrateVelocityAndForces,
            );
            let veh_isometry = Isometry::from(veh_transform);
            // Projection of the rotation of the vehicle on the Y axis
            let projection = veh_isometry.orientation.xyz().dot(glam::Vec3::Y);
            let base_quat_nonorm =
                glam::Quat::from_xyzw(0.0, projection, 0.0, veh_isometry.orientation.w);
            let validity = base_quat_nonorm.length();
            let base_quat = if validity > 1.0e-6 {
                base_quat_nonorm / validity
            } else {
                self.last_camera_base_quat
            };

            let camera_dt = self.last_camera_update.elapsed().as_secs_f32();
            self.last_camera_update = time::Instant::now();

            let cc = self.screenshot_camera.as_ref().unwrap_or(&self.cam_config);
            let smooth_t = (-camera_dt * cc.speed * validity).exp();
            let smooth_quat = base_quat.lerp(self.last_camera_base_quat, smooth_t);
            let (cam_anchor, extra_dist, extra_fov) = if self.screenshot_camera.is_some() {
                (veh_isometry.position, 0.0, 0.0)
            } else {
                let anchor = self.spring_cam.step(veh_isometry.position, camera_dt);
                let (lin, _) = self.engine.get_velocity(self.vehicle.body_handle);
                let (d, f) = camera::speed_pullback(glam::Vec3::from(lin).length());
                (anchor, d, f)
            };
            let base = Isometry {
                position: cam_anchor,
                orientation: smooth_quat,
            };
            self.last_camera_base_quat = smooth_quat;

            let dist = cc.distance + extra_dist;
            let source = glam::Vec3::from(cc.target)
                + dist
                    * glam::Vec3::new(
                        -cc.azimuth.sin() * cc.altitude.cos(),
                        cc.altitude.sin(),
                        -cc.azimuth.cos() * cc.altitude.cos(),
                    );
            let local_affine = glam::Affine3::look_at_rh(source, cc.target.into(), glam::Vec3::Y);
            let local = Isometry {
                position: local_affine.translation,
                orientation: glam::Quat::from_affine3(&local_affine),
            };
            blade_engine::FrameCamera {
                transform: (base * local.inverse()).to_blade(),
                fov_y: cc.fov + extra_fov,
            }
        };

        let primitives = self
            .egui_state
            .egui_ctx()
            .tessellate(egui_output.shapes, egui_output.pixels_per_point);
        self.engine.render(
            &camera,
            &primitives,
            &egui_output.textures_delta,
            self.window.inner_size(),
            self.window.scale_factor() as f32,
        );

        egui_output.viewport_output[&self.egui_viewport_id].repaint_delay
    }
}

struct App {
    game: Option<Game>,
}

impl winit::application::ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &winit::event_loop::ActiveEventLoop) {
        self.game = Some(Game::new(event_loop));
    }

    fn about_to_wait(&mut self, _event_loop: &winit::event_loop::ActiveEventLoop) {
        if let Some(game) = &self.game {
            game.window.request_redraw();
        }
    }

    fn window_event(
        &mut self,
        event_loop: &winit::event_loop::ActiveEventLoop,
        _window_id: winit::window::WindowId,
        event: winit::event::WindowEvent,
    ) {
        let game = self.game.as_mut().unwrap();
        match game.on_event(&event) {
            Ok(control_flow) => {
                event_loop.set_control_flow(control_flow);
            }
            Err(QuitEvent) => {
                event_loop.exit();
            }
        }
    }
}

/// Minimum damage expected from a smoke run that fires a selected weapon.
fn smoke_expected_damage(action: &str) -> Option<f32> {
    match action {
        "seeker" => Some(weapons::SEEKER_DAMAGE),
        "shrapnel" => Some(weapons::SHRAPNEL_PELLET_DAMAGE),
        "cannon" => Some(PROJECTILE_DAMAGE),
        _ => None,
    }
}

fn main() {
    env_logger::init();
    if std::env::var_os("SCREECH_SMOKE").is_some() || std::env::args().any(|a| a == "--smoke") {
        log::info!("Smoke mode: init, render ~{SMOKE_FRAMES} frames, exit 0");
    }
    if let Some(req) = screenshot_arg() {
        let kind = if req.official {
            "official camera"
        } else {
            "play camera"
        };
        log::info!(
            "Screenshot mode ({kind}): render ~{SCREENSHOT_FRAMES} frames at {SCREENSHOT_WIDTH}x{SCREENSHOT_HEIGHT}, then exit (capture {:?})",
            req.path
        );
    }
    let event_loop = winit::event_loop::EventLoop::new().unwrap();
    let mut app = App { game: None };
    event_loop.run_app(&mut app).unwrap();
}
