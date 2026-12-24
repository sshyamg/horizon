//! `PLAYER_HURT_ENTITY` at every player-caused mob hurt (melee, mace smash,
//! sweep, spear, thorns) and `ENTITY_HURT_PLAYER` for mob and environmental
//! player hurts, each exactly where `LivingEntity.hurtServer` fires them.
use crate::game::{
    Game,
    dragon::{Dragon, SPECIAL},
    native_machines::tests::server_game,
};
use horizon_client::{
    advancements::{Advancement, Criterion, Rewards, Tree},
    items::ItemStack,
    mobs::{Damage, DamageKind, Mob, Who},
    motion::PlayerMotion,
};
use horizon_core::geometry::{Aabb, Vec3};
use horizon_world::lazy_json::LazyJson;
use std::sync::Arc;

fn tree_with(criteria: &[(&str, &str, serde_json::Value)]) -> Tree {
    let mut tree = Tree::default();
    for (i, (id, trigger, conditions)) in criteria.iter().enumerate() {
        tree.list.push(Advancement {
            id: (*id).into(),
            parent: None,
            display: None,
            criteria: vec![Criterion {
                name: "hit".into(),
                trigger: (*trigger).into(),
                conditions: LazyJson::from(conditions.clone()),
            }],
            requirements: vec![vec!["hit".into()]],
            rewards: Rewards::default(),
        });
        tree.by_id.insert((*id).into(), i);
        tree.by_trigger
            .entry((*trigger).into())
            .or_default()
            .push((i, 0));
    }
    tree.index_nbt();
    tree
}

fn game_with(criteria: &[(&str, &str, serde_json::Value)]) -> Game<'static> {
    // The borrowed-resources slot `server_game` takes, leaked so the
    // returned game is 'static, as the fixture's own wrapper used to do.
    let resources: &'static mut Option<Arc<crate::game::Resources>> = Box::leak(Box::new(None));
    let mut game = server_game(resources);
    game.options.dedicated = None;
    game.build_registries();
    let mut player = PlayerMotion::new(game.motion, Vec3::new(0.5, 64.0, 0.5)).unwrap();
    player.entity_id = 7;
    game.player = Some(player);
    game.adv.tree = Arc::new(tree_with(criteria));
    game.adv.loaded = true;
    game
}

fn mob(game: &mut Game<'_>, id: u32, kind: &str, at: Vec3) {
    let kind = game.res.mob_types().get(kind).unwrap().clone();
    game.mobs.push(Mob::new(id, kind, at, 0.0));
}

/// Every player-caused hurt kind shares the one `hurt_by_player` entry, and
/// each fires `player_hurt_entity` with its own damage amount: the melee
/// hit, a mace smash, a spear stab and a thorns reflect.
#[test]
#[ignore = "daily"]
fn player_hurt_entity_fires_for_melee_smash_spear_and_thorns_hurts() {
    let at = [0.5, 64.0, 0.5];
    for (label, source, amount) in [
        ("melee", Damage::player(at), 2.0),
        ("mace smash", Damage::mace(at), 3.0),
        ("spear", Damage::spear(at), 4.0),
        (
            "thorns",
            Damage {
                kind: DamageKind::Thorns,
                ..Damage::player(at)
            },
            5.0,
        ),
    ] {
        let mut game = game_with(&[(
            "test:hurt",
            "minecraft:player_hurt_entity",
            serde_json::json!({"damage": {"dealt": amount}}),
        )]);
        mob(&mut game, 42, "minecraft:pig", Vec3::new(1.5, 64.0, 0.5));
        assert!(
            !game.adv.progress.has("test:hurt", "hit"),
            "{label}: granted before any hurt"
        );
        assert!(
            game.hurt_by_player(0, amount, source),
            "{label}: hurt refused"
        );
        assert!(
            game.adv.progress.has("test:hurt", "hit"),
            "{label}: player_hurt_entity did not grant"
        );
    }
}

/// A sweep's secondary victim is hurt through the same entry: its
/// `player_hurt_entity` criterion grants although the main target was
/// somebody else (here, nobody: the sweep is driven directly).
#[test]
#[ignore = "daily"]
fn a_sweep_secondary_hurt_fires_player_hurt_entity() {
    let mut game = game_with(&[(
        "test:sweep",
        "minecraft:player_hurt_entity",
        serde_json::json!({}),
    )]);
    game.inventory[game.selected] = Some(ItemStack::new("minecraft:iron_sword", 1));
    mob(&mut game, 42, "minecraft:pig", Vec3::new(1.5, 64.0, 0.5));
    let area = Aabb::new(Vec3::new(0.0, 63.0, 0.0), Vec3::new(3.0, 65.0, 2.0));
    game.sweep_damage(area, crate::game::mace::Spared::Nothing, 1.0);
    assert!(game.mobs[0].health < 20.0, "the sweep hurt the pig");
    assert!(
        game.adv.progress.has("test:sweep", "hit"),
        "sweep secondary victim fired no player_hurt_entity"
    );
}

/// The reflected thorns hit is the player's own damage to the attacker:
/// `PLAYER_HURT_ENTITY` fires for it as the attacker takes it.
#[test]
#[ignore = "daily"]
fn thorns_reflect_fires_player_hurt_entity() {
    let mut game = game_with(&[(
        "test:thorns",
        "minecraft:player_hurt_entity",
        serde_json::json!({}),
    )]);
    let mut chest = ItemStack::new("minecraft:diamond_chestplate", 1);
    chest.data_mut().enchantments = vec![("minecraft:thorns".into(), 255)];
    game.armor[1] = Some(chest);
    mob(&mut game, 42, "minecraft:zombie", Vec3::new(0.5, 64.0, 0.5));
    game.thorns(42);
    assert!(game.mobs[0].health < 20.0, "thorns hurt the zombie");
    assert!(
        game.adv.progress.has("test:thorns", "hit"),
        "thorns reflect fired no player_hurt_entity"
    );
}

/// `ENTITY_HURT_PLAYER` fires for a mob's hit (with the amount dealt) and
/// for an environmental hurt with no entity behind it (`fall` here), once
/// the hurt's events drain into the combat record.
#[test]
#[ignore = "daily"]
fn entity_hurt_player_fires_for_mob_and_environmental_hurts() {
    let mut game = game_with(&[
        (
            "test:mob",
            "minecraft:entity_hurt_player",
            serde_json::json!({"damage": {"dealt": 3.0}}),
        ),
        (
            "test:other",
            "minecraft:entity_hurt_player",
            serde_json::json!({"damage": {"dealt": 4.0}}),
        ),
    ]);
    mob(&mut game, 42, "minecraft:zombie", Vec3::new(2.5, 64.0, 0.5));
    assert!(game.hurt_player_from(
        3.0,
        Some([2.5, 64.0, 0.5]),
        "minecraft:mob_attack",
        Some(Some(42)),
        false,
    ));
    let events = std::mem::take(&mut game.player.as_mut().unwrap().events);
    game.record_combat(&events);
    assert!(
        game.adv.progress.has("test:mob", "hit"),
        "mob hit fired no entity_hurt_player"
    );
    assert!(
        !game.adv.progress.has("test:other", "hit"),
        "a dealt-3 hit granted the dealt-4 criterion"
    );

    // A fall: no causing entity, still ENTITY_HURT_PLAYER in vanilla, and
    // direct: a sourceless `DamageSource` has direct == causing (both
    // absent), so it satisfies `is_direct: true`, never `false`.
    let mut game = game_with(&[
        (
            "test:fall",
            "minecraft:entity_hurt_player",
            serde_json::json!({"damage": {"dealt": 5.0}}),
        ),
        (
            "test:fall_direct",
            "minecraft:entity_hurt_player",
            serde_json::json!({"damage": {"type": {"is_direct": true}, "dealt": 5.0}}),
        ),
        (
            "test:fall_indirect",
            "minecraft:entity_hurt_player",
            serde_json::json!({"damage": {"type": {"is_direct": false}, "dealt": 5.0}}),
        ),
    ]);
    game.hurt_player_by("minecraft:fall", 5.0);
    let events = std::mem::take(&mut game.player.as_mut().unwrap().events);
    game.record_combat(&events);
    assert!(
        game.adv.progress.has("test:fall", "hit"),
        "environmental hurt fired no entity_hurt_player"
    );
    assert!(
        game.adv.progress.has("test:fall_direct", "hit"),
        "a sourceless fall is direct (direct == causing, both absent)"
    );
    assert!(
        !game.adv.progress.has("test:fall_indirect", "hit"),
        "a sourceless fall granted an is_direct: false criterion"
    );
}

/// A sulfur cube with a block shrugs a spear hit off before the
/// `LivingEntity.hurtServer` tail: the hurt reports success (the cube is
/// only knocked about) but `PLAYER_HURT_ENTITY` must not fire. Without the
/// block the same spear hit reaches the tail and fires.
#[test]
#[ignore = "daily"]
fn an_immune_sulfur_cube_spear_hit_fires_no_player_hurt_entity() {
    let at = [0.5, 64.0, 0.5];
    let mut game = game_with(&[(
        "test:cube",
        "minecraft:player_hurt_entity",
        serde_json::json!({"damage": {"dealt": 4.0}}),
    )]);
    mob(
        &mut game,
        42,
        "minecraft:sulfur_cube",
        Vec3::new(1.5, 64.0, 0.5),
    );
    game.mobs[0]
        .extra
        .set_body(Some("minecraft:magma_block".into()));
    assert!(
        game.hurt_by_player(0, 4.0, Damage::spear(at)),
        "the cube shrugs the hit off, reporting success"
    );
    assert!(
        !game.adv.progress.has("test:cube", "hit"),
        "immune spear hit fired player_hurt_entity without the hurt tail"
    );

    let mut game = game_with(&[(
        "test:cube",
        "minecraft:player_hurt_entity",
        serde_json::json!({"damage": {"dealt": 4.0}}),
    )]);
    mob(
        &mut game,
        42,
        "minecraft:sulfur_cube",
        Vec3::new(1.5, 64.0, 0.5),
    );
    assert!(
        game.hurt_by_player(0, 4.0, Damage::spear(at)),
        "spear hurt refused"
    );
    assert!(
        game.adv.progress.has("test:cube", "hit"),
        "spear hit on a block-less cube fired no player_hurt_entity"
    );
}

/// `ENTITY_HURT_PLAYER` reads the player's effects at the hurt, not when
/// the stashed view drains: levitation applied after the hit (a shulker
/// bullet) cannot satisfy the criterion on that hit, but levitation
/// already present at the hurt can.
#[test]
#[ignore = "daily"]
fn entity_hurt_player_reads_effects_at_the_hurt_not_the_drain() {
    let criteria = [
        (
            "test:levitating",
            "minecraft:entity_hurt_player",
            serde_json::json!({
                "player": {"effects": {"minecraft:levitation": {}}},
                "damage": {"dealt": 3.0},
            }),
        ),
        (
            "test:plain",
            "minecraft:entity_hurt_player",
            serde_json::json!({"damage": {"dealt": 3.0}}),
        ),
    ];
    // Levitation lands between the hurt and the drain: no grant for it.
    let mut game = game_with(&criteria);
    mob(&mut game, 42, "minecraft:zombie", Vec3::new(2.5, 64.0, 0.5));
    assert!(game.hurt_player_from(
        3.0,
        Some([2.5, 64.0, 0.5]),
        "minecraft:mob_attack",
        Some(Some(42)),
        false,
    ));
    game.give_player_effect("minecraft:levitation", 100, 0);
    let events = std::mem::take(&mut game.player.as_mut().unwrap().events);
    game.record_combat(&events);
    assert!(
        game.adv.progress.has("test:plain", "hit"),
        "mob hit fired no entity_hurt_player"
    );
    assert!(
        !game.adv.progress.has("test:levitating", "hit"),
        "levitation applied after the hurt granted on that hurt"
    );

    // Levitation already up at the hurt: grants.
    let mut game = game_with(&criteria);
    mob(&mut game, 42, "minecraft:zombie", Vec3::new(2.5, 64.0, 0.5));
    game.give_player_effect("minecraft:levitation", 100, 0);
    assert!(game.hurt_player_from(
        3.0,
        Some([2.5, 64.0, 0.5]),
        "minecraft:mob_attack",
        Some(Some(42)),
        false,
    ));
    let events = std::mem::take(&mut game.player.as_mut().unwrap().events);
    game.record_combat(&events);
    assert!(
        game.adv.progress.has("test:levitating", "hit"),
        "levitation present at the hurt fired no entity_hurt_player"
    );
}

/// On Hard a skeleton's 4.0 arrow scales to a 6.0 `original` before the
/// `Criterion` event, while the stashed view holds the pre-scaling 4.0:
/// the hurt must still take its stashed (indirect) view, with `dealt`
/// read from the event's 6.0, not fall back to an attacker-as-direct
/// view evaluated with drain-time state.
#[test]
#[ignore = "daily"]
fn entity_hurt_player_takes_the_stashed_view_after_difficulty_scaling() {
    let mut game = game_with(&[
        (
            "test:scaled_indirect",
            "minecraft:entity_hurt_player",
            serde_json::json!({"damage": {"dealt": 6.0, "type": {"is_direct": false}}}),
        ),
        (
            "test:scaled_direct",
            "minecraft:entity_hurt_player",
            serde_json::json!({"damage": {"dealt": 6.0, "type": {"is_direct": true}}}),
        ),
    ]);
    game.world.health_rules.difficulty = horizon_world::food::Difficulty::Hard;
    mob(
        &mut game,
        42,
        "minecraft:skeleton",
        Vec3::new(2.5, 64.0, 0.5),
    );
    assert!(game.hurt_player_from(
        4.0,
        Some([2.5, 64.0, 0.5]),
        "minecraft:arrow",
        Some(Some(42)),
        false,
    ));
    let events = std::mem::take(&mut game.player.as_mut().unwrap().events);
    game.record_combat(&events);
    assert!(
        game.adv.progress.has("test:scaled_indirect", "hit"),
        "scaled arrow hurt missed its stashed indirect view"
    );
    assert!(
        !game.adv.progress.has("test:scaled_direct", "hit"),
        "scaled arrow hurt granted an is_direct: true criterion"
    );
}

/// A hurt with no stashed view (`indirectMagic(cloud, dragon)` through
/// `hurt_player_by`, the causing dragon noted as the attacker) reports
/// the cloud, not the causing entity, as direct: `is_direct: false`.
/// The fallback holds no view of the direct entity, so it must not
/// credit the attacker as direct.
#[test]
#[ignore = "daily"]
fn entity_hurt_player_fallback_view_is_indirect_for_indirect_magic() {
    let mut game = game_with(&[
        (
            "test:indirect",
            "minecraft:entity_hurt_player",
            serde_json::json!({"damage": {"type": {"is_direct": false}}}),
        ),
        (
            "test:direct",
            "minecraft:entity_hurt_player",
            serde_json::json!({"damage": {"type": {"is_direct": true}}}),
        ),
    ]);
    mob(
        &mut game,
        42,
        "minecraft:skeleton",
        Vec3::new(2.5, 64.0, 0.5),
    );
    game.note_attacker("minecraft:indirect_magic", 42);
    game.hurt_player_by("minecraft:indirect_magic", 3.0);
    let events = std::mem::take(&mut game.player.as_mut().unwrap().events);
    game.record_combat(&events);
    assert!(
        game.adv.progress.has("test:indirect", "hit"),
        "indirect_magic fallback hurt was not reported indirect"
    );
    assert!(
        !game.adv.progress.has("test:direct", "hit"),
        "indirect_magic fallback hurt granted an is_direct: true criterion"
    );
}

/// A hit on the dragon fires with the damage of the part it met
/// (`EnderDragon.hurt`): whole on the head, a quarter plus one on the body. So a
/// smash of 100 on the head earns `adventure/overoverkill`. A hit the damage
/// cooldown absorbs returns before the trigger.
#[test]
#[ignore = "daily"]
fn a_hit_on_the_dragon_fires_player_hurt_entity_with_the_parts_damage() {
    let smash = |dealt: serde_json::Value| {
        serde_json::json!({"damage": {
            "dealt": dealt,
            "type": {"tags": [{"expected": true, "id": "#minecraft:mace_smash"}]},
        }})
    };
    let hurt = "minecraft:player_hurt_entity";
    // The player's 1 and a 100 block smash: 3 * 4 + 5 * 2 + 92 = 114.
    for (part, dealt, overkill) in [(0, 115.0, true), (2, 115.0 / 4.0 + 1.0, false)] {
        let mut game = game_with(&[
            (
                "test:overkill",
                hurt,
                smash(serde_json::json!({"min": 100.0})),
            ),
            ("test:dealt", hurt, smash(serde_json::json!(dealt))),
            (
                "test:absorbed",
                hurt,
                serde_json::json!({"damage": {"dealt": {"max": 2.0}}}),
            ),
        ]);
        let mut dragon = Dragon::new(Vec3::new(0.5, 64.0, 8.5), 0.0, 0);
        dragon.id = 225_300;
        game.dragon.replace(dragon);
        game.creative = false;
        game.inventory[game.selected] = Some(ItemStack::new("minecraft:mace", 1));
        for fall in [100.0, 0.0] {
            game.attack_ticks = 100;
            game.player.as_mut().unwrap().fall_distance = fall;
            assert!(game.strike_dragon(SPECIAL + part));
        }
        let has = |id| game.adv.progress.has(id, "hit");
        assert!(has("test:dealt"), "part {part}");
        assert_eq!(has("test:overkill"), overkill, "part {part}");
        assert!(!has("test:absorbed"), "part {part}");
    }
}

/// `ENTITY_HURT_PLAYER` names the projectile that hit the player as
/// `damage.type.direct_entity` (with its position and `nbt`), across
/// arrows, spectral arrows, snowballs, llama spit (outside `#is_projectile`),
/// wither skulls, fireballs and `/damage … by`. Ownerless wither skulls
/// stay `magic` with no direct entity, and early-returning projectiles do
/// not leak into a later hit.
#[test]
#[ignore = "daily"]
fn entity_hurt_player_names_the_projectile_direct_entity() {
    use horizon_client::projectiles::{Hit, Projectile, ProjectileKind};

    let drain = |game: &mut Game<'_>| {
        let events = std::mem::take(&mut game.player.as_mut().unwrap().events);
        game.record_combat(&events);
    };
    let direct_cond = |ty: &str, extra: serde_json::Value| {
        let mut pred = serde_json::Map::new();
        pred.insert("minecraft:entity_type".into(), serde_json::json!(ty));
        if let serde_json::Value::Object(map) = extra {
            pred.extend(map);
        }
        serde_json::json!({"damage": {"type": {"direct_entity": pred}}})
    };

    // 1. Skeleton crit arrow: type, nbt, current position (not previous), source, is_direct=false.
    let mut game = game_with(&[
        (
            "test:arrow_crit",
            "minecraft:entity_hurt_player",
            serde_json::json!({"damage": {"type": {
                "direct_entity": {
                    "minecraft:entity_type": "minecraft:arrow",
                    "minecraft:nbt": "{crit:1b}",
                    "minecraft:distance": {"horizontal": {"max": 2.0}}
                },
                "source_entity": {"minecraft:entity_type": "minecraft:skeleton"},
                "is_direct": false
            }}}),
        ),
        (
            "test:arrow_plain",
            "minecraft:entity_hurt_player",
            direct_cond(
                "minecraft:arrow",
                serde_json::json!({"minecraft:nbt": "{crit:0b}"}),
            ),
        ),
        (
            "test:spectral",
            "minecraft:entity_hurt_player",
            direct_cond("minecraft:spectral_arrow", serde_json::json!({})),
        ),
        (
            "test:direct_true",
            "minecraft:entity_hurt_player",
            serde_json::json!({"damage": {"type": {"is_direct": true}}}),
        ),
    ]);
    mob(
        &mut game,
        42,
        "minecraft:skeleton",
        Vec3::new(10.5, 64.0, 0.5),
    );
    let mut arrow = Projectile::new(
        ProjectileKind::Arrow {
            base_damage: 2.0,
            critical: true,
            effect: None,
        },
        Vec3::new(1.5, 65.0, 0.5),
        Some(Who::Mob(42)),
    );
    arrow.id = 101;
    arrow.previous = Vec3::new(10.5, 65.0, 0.5);
    arrow.velocity = Vec3::new(-1.0, 0.0, 0.0);
    game.projectile_hit(
        &arrow,
        Hit::Entity {
            who: Who::Player,
            at: arrow.position,
        },
    )
    .unwrap();
    drain(&mut game);
    assert!(game.adv.progress.has("test:arrow_crit", "hit"));
    assert!(!game.adv.progress.has("test:arrow_plain", "hit"));
    assert!(!game.adv.progress.has("test:spectral", "hit"));
    assert!(!game.adv.progress.has("test:direct_true", "hit"));

    // 2. Spectral arrow reports minecraft:spectral_arrow, not minecraft:arrow.
    let mut game = game_with(&[
        (
            "test:arrow",
            "minecraft:entity_hurt_player",
            direct_cond("minecraft:arrow", serde_json::json!({})),
        ),
        (
            "test:spectral",
            "minecraft:entity_hurt_player",
            direct_cond("minecraft:spectral_arrow", serde_json::json!({})),
        ),
    ]);
    mob(
        &mut game,
        42,
        "minecraft:skeleton",
        Vec3::new(5.5, 64.0, 0.5),
    );
    let mut spectral = Projectile::new(
        ProjectileKind::Arrow {
            base_damage: 2.0,
            critical: false,
            effect: None,
        },
        Vec3::new(1.0, 65.0, 0.5),
        Some(Who::Mob(42)),
    );
    spectral.id = 102;
    spectral.velocity = Vec3::new(-1.0, 0.0, 0.0);
    spectral.arrow.as_mut().unwrap().spectral = true;
    spectral.arrow.as_mut().unwrap().pickup_item =
        ItemStack::new("minecraft:spectral_arrow", 1);
    game.projectile_hit(
        &spectral,
        Hit::Entity {
            who: Who::Player,
            at: spectral.position,
        },
    )
    .unwrap();
    drain(&mut game);
    assert!(game.adv.progress.has("test:spectral", "hit"));
    assert!(!game.adv.progress.has("test:arrow", "hit"));

    // 3. Ice ball (`minecraft:thrown`, > 0 damage) reports minecraft:ice_ball and its saved Item.
    // (A 0-damage snowball is refused by 26.4 `Player.hurtServer` before `ENTITY_HURT_PLAYER`.)
    let mut game = game_with(&[
        (
            "test:ice_ball",
            "minecraft:entity_hurt_player",
            serde_json::json!({"damage": {"type": {
                "direct_entity": {
                    "minecraft:entity_type": "minecraft:ice_ball",
                    "minecraft:nbt": "{Item:{id:\"minecraft:ice_ball\"}}"
                },
                "is_direct": false
            }}}),
        ),
        (
            "test:snowball",
            "minecraft:entity_hurt_player",
            direct_cond("minecraft:snowball", serde_json::json!({})),
        ),
    ]);
    let mut ice_ball = Projectile::new(ProjectileKind::IceBall, Vec3::new(1.0, 65.0, 0.5), None);
    ice_ball.id = 103;
    ice_ball.velocity = Vec3::new(-2.0, 0.0, 0.0);
    game.projectile_hit(
        &ice_ball,
        Hit::Entity {
            who: Who::Player,
            at: ice_ball.position,
        },
    )
    .unwrap();
    drain(&mut game);
    assert!(game.adv.progress.has("test:ice_ball", "hit"));
    assert!(!game.adv.progress.has("test:snowball", "hit"));

    // 4. Owned llama spit (`minecraft:spit` is outside `#is_projectile`).
    let mut game = game_with(&[
        (
            "test:spit",
            "minecraft:entity_hurt_player",
            serde_json::json!({"damage": {"type": {
                "direct_entity": {"minecraft:entity_type": "minecraft:llama_spit"},
                "is_direct": false
            }}}),
        ),
        (
            "test:direct_true",
            "minecraft:entity_hurt_player",
            serde_json::json!({"damage": {"type": {"is_direct": true}}}),
        ),
    ]);
    mob(&mut game, 42, "minecraft:llama", Vec3::new(3.5, 64.0, 0.5));
    let mut spit = Projectile::new(
        ProjectileKind::LlamaSpit,
        Vec3::new(1.0, 65.0, 0.5),
        Some(Who::Mob(42)),
    );
    spit.id = 104;
    game.projectile_hit(
        &spit,
        Hit::Entity {
            who: Who::Player,
            at: spit.position,
        },
    )
    .unwrap();
    drain(&mut game);
    assert!(game.adv.progress.has("test:spit", "hit"));
    assert!(!game.adv.progress.has("test:direct_true", "hit"));

    // 5. Wither skull: owned names the skull; ownerless stays magic with no direct entity.
    for owned in [true, false] {
        let mut game = game_with(&[
            (
                "test:skull",
                "minecraft:entity_hurt_player",
                direct_cond("minecraft:wither_skull", serde_json::json!({})),
            ),
            (
                "test:direct_true",
                "minecraft:entity_hurt_player",
                serde_json::json!({"damage": {"type": {"is_direct": true}}}),
            ),
        ]);
        let owner = owned.then(|| {
            mob(
                &mut game,
                42,
                "minecraft:wither",
                Vec3::new(5.5, 64.0, 0.5),
            );
            Who::Mob(42)
        });
        let mut skull = Projectile::new(
            ProjectileKind::WitherSkull { dangerous: false },
            Vec3::new(1.0, 65.0, 0.5),
            owner,
        );
        skull.id = 105;
        game.projectile_hit(
            &skull,
            Hit::Entity {
                who: Who::Player,
                at: skull.position,
            },
        )
        .unwrap();
        drain(&mut game);
        assert_eq!(game.adv.progress.has("test:skull", "hit"), owned);
        assert_eq!(game.adv.progress.has("test:direct_true", "hit"), !owned);
    }

    // 6. Early-returning projectiles (ownerless llama spit, dragon fireball) do not leak.
    let mut game = game_with(&[
        (
            "test:spit",
            "minecraft:entity_hurt_player",
            direct_cond("minecraft:llama_spit", serde_json::json!({})),
        ),
        (
            "test:dragon_fireball",
            "minecraft:entity_hurt_player",
            direct_cond("minecraft:dragon_fireball", serde_json::json!({})),
        ),
        (
            "test:zombie",
            "minecraft:entity_hurt_player",
            serde_json::json!({"damage": {"type": {
                "direct_entity": {"minecraft:entity_type": "minecraft:zombie"},
                "is_direct": true
            }}}),
        ),
    ]);
    let mut spit = Projectile::new(ProjectileKind::LlamaSpit, Vec3::new(1.0, 65.0, 0.5), None);
    spit.id = 106;
    game.projectile_hit(
        &spit,
        Hit::Entity {
            who: Who::Player,
            at: spit.position,
        },
    )
    .unwrap();
    let mut dfb = Projectile::new(
        ProjectileKind::DragonFireball,
        Vec3::new(1.0, 65.0, 0.5),
        None,
    );
    dfb.id = 107;
    game.projectile_hit(
        &dfb,
        Hit::Entity {
            who: Who::Player,
            at: dfb.position,
        },
    )
    .unwrap();
    mob(
        &mut game,
        42,
        "minecraft:zombie",
        Vec3::new(1.5, 64.0, 0.5),
    );
    assert!(game.hurt_player_from(
        3.0,
        Some([1.5, 64.0, 0.5]),
        "minecraft:mob_attack",
        Some(Some(42)),
        false,
    ));
    drain(&mut game);
    assert!(game.adv.progress.has("test:zombie", "hit"));
    assert!(!game.adv.progress.has("test:spit", "hit"));
    assert!(!game.adv.progress.has("test:dragon_fireball", "hit"));

    // 7. `/damage @s 2 minecraft:arrow by <snowball>` names the snowball and its nbt.
    let mut game = game_with(&[
        (
            "test:snowball",
            "minecraft:entity_hurt_player",
            direct_cond(
                "minecraft:snowball",
                serde_json::json!({"minecraft:nbt": "{Item:{id:\"minecraft:snowball\"}}"}),
            ),
        ),
        (
            "test:arrow",
            "minecraft:entity_hurt_player",
            direct_cond("minecraft:arrow", serde_json::json!({})),
        ),
    ]);
    game.set_allow_commands(true);
    assert!(game.run_command("summon minecraft:snowball 0.5 65 0.5 {NoGravity:1b}"));
    assert!(game.run_command("damage @s 2 minecraft:arrow by @e[type=minecraft:snowball,limit=1]"));
    drain(&mut game);
    assert!(game.adv.progress.has("test:snowball", "hit"));
    assert!(!game.adv.progress.has("test:arrow", "hit"));

    // 8. Large fireball direct hit names minecraft:fireball.
    let mut game = game_with(&[(
        "test:fireball",
        "minecraft:entity_hurt_player",
        serde_json::json!({"damage": {"type": {
            "direct_entity": {"minecraft:entity_type": "minecraft:fireball"},
            "is_direct": false
        }}}),
    )]);
    let mut fireball = Projectile::new(
        ProjectileKind::LargeFireball { power: 1 },
        Vec3::new(1.0, 65.0, 0.5),
        None,
    );
    fireball.id = 108;
    game.projectile_hit(
        &fireball,
        Hit::Entity {
            who: Who::Player,
            at: fireball.position,
        },
    )
    .unwrap();
    drain(&mut game);
    assert!(game.adv.progress.has("test:fireball", "hit"));
}
