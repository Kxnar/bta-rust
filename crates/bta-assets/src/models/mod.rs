//! Dragonfly / Mojang-style JSON block model resolver and the mesher-facing
//! [`BlockVisualLookup`].

mod bake;
mod raw;
pub use bake::{
    Archetype, BakedElement, BakedFace, BakedModel, BlockVisual, BlockVisualLookup, LeavesQuality,
    NO_MODEL, TintSource,
};
pub(crate) use raw::ModelDisplayOverrides;
pub(crate) use raw::{BlockModelExtras, THIRD_PERSON_BLOCK};
pub use raw::{ModelDisplayPos, ModelLibrary, default_uv};
#[cfg(test)]
mod tests {
    use super::*;
    use crate::atlas::{BlockTextureArray, MISSING_NAME};
    use bta_core::registry::RegistryBundle;
    use std::collections::BTreeMap;

    fn lib(entries: &[(&str, &str)]) -> ModelLibrary {
        let mut l = ModelLibrary::default();
        for (id, json) in entries {
            l.insert_json(id.to_string(), json.as_bytes());
        }
        assert!(l.errors.is_empty(), "{:?}", l.errors);
        l
    }

    const BLOCK: &str = r##"{ "textures": { "particle": "#up" } }"##;
    const CUBE: &str = r##"{
        "parent": "block/block",
        "textures": { "particle_up": "#up" },
        "elements": [{ "from": [0,0,0], "to": [16,16,16], "faces": {
            "down":  { "texture": "#down", "cullface": "down" },
            "up":    { "texture": "#up", "cullface": "up" },
            "north": { "texture": "#north", "cullface": "north" },
            "south": { "texture": "#south", "cullface": "south" },
            "west":  { "texture": "#west", "cullface": "west" },
            "east":  { "texture": "#east", "cullface": "east", "tintindex": 0 }
        }}]
    }"##;
    const CUBE_ALL: &str = r##"{ "parent": "block/cube", "textures": {
        "down": "#all", "up": "#all", "north": "#all", "east": "#all", "south": "#all", "west": "#all" } }"##;
    const CUBE_BT: &str = r##"{ "parent": "minecraft:block/cube", "textures": {
        "down": "#bottom", "up": "#top", "north": "#side", "east": "#side", "south": "#side", "west": "#side" } }"##;

    #[test]
    fn model_resolution_inheritance_and_cycles() {
        {
            let models = lib(&[
                ("minecraft:block/absent_slab", "null"),
                ("minecraft:block/blank_slab", " \r\n"),
                ("minecraft:block/intentional_empty", r#"{"elements":[]}"#),
            ])
            .resolve_all();
            for name in ["absent_slab", "blank_slab"] {
                let model = &models[&format!("minecraft:block/{name}")];
                assert!(model.ambient_occlusion);
                assert_eq!(model.elements.len(), 1);
                let cube = &model.elements[0];
                assert_eq!(cube.from, [0.; 3]);
                assert_eq!(cube.to, [16.; 3]);
                for face in &cube.faces {
                    let face = face.as_ref().unwrap();
                    assert_eq!(face.texture, "minecraft:block/missing");
                    assert_eq!(face.cull_face, None);
                    assert_eq!(face.uv, [0., 0., 16., 16.]);
                }
            }
            assert!(
                models["minecraft:block/intentional_empty"]
                    .elements
                    .is_empty()
            );
        }
        {
            let models = lib(&[
                (
                    "minecraft:block/parent",
                    r#"{"display":{"gui":{"translation":[2,-3,1]},"firstperson_lefthand":{"rotation":[0,15,0]}}}"#,
                ),
                (
                    "minecraft:block/child",
                    r#"{"parent":"block/parent","display":{"firstperson_righthand":{"translation":[4,2,-6],"rotation":[18,59,-33],"scale":[0.55,1.25,0.75]}}}"#,
                ),
            ]);
            let overrides = models.display_overrides(&["minecraft:block/parent".into()].into());
            let display = &overrides["minecraft:block/child"];
            assert_eq!(display["gui"].translation, [2., -3., 1.]);
            assert_eq!(display["gui"].scale, [1.; 3]);
            for hand in ["firstperson_righthand", "firstperson_lefthand"] {
                assert_eq!(display[hand].translation, [4., 2., -6.]);
                assert_eq!(display[hand].rotation, [18., 59., -33.]);
                assert_eq!(display[hand].scale, [0.55, 1.25, 0.75]);
            }
        }
        {
            let l = lib(&[
                ("minecraft:block/block", BLOCK),
                ("minecraft:block/cube", CUBE),
                ("minecraft:block/cube_all", CUBE_ALL),
                (
                    "minecraft:block/stone",
                    r#"{ "parent": "minecraft:block/cube_all", "textures": { "all": "minecraft:block/stone" } }"#,
                ),
            ]);
            let chain: Vec<&str> = l
                .chain("minecraft:block/stone")
                .into_iter()
                .map(|(k, _)| k)
                .collect();
            assert_eq!(
                chain,
                [
                    "minecraft:block/stone",
                    "minecraft:block/cube_all",
                    "minecraft:block/cube",
                    "minecraft:block/block"
                ]
            );
            let m = l.resolve("minecraft:block/stone").unwrap();
            assert_eq!(m.elements.len(), 1);
            for f in m.elements[0].faces.iter() {
                assert_eq!(f.as_ref().unwrap().texture, "minecraft:block/stone");
            }
            assert_eq!(m.elements[0].faces[5].as_ref().unwrap().tint_index, 0);
            assert_eq!(m.elements[0].faces[1].as_ref().unwrap().cull_face, Some(1));
            assert_eq!(m.particle.as_deref(), Some("minecraft:block/stone"));
            assert!(m.ambient_occlusion);
        }
        {
            let l = lib(&[
                ("minecraft:block/block", BLOCK),
                ("minecraft:block/cube", CUBE),
                ("minecraft:block/cube_bottom_top", CUBE_BT),
                (
                    "minecraft:block/grass",
                    r#"{ "parent": "block/cube_bottom_top", "textures": {
                "top": "block/grass/top", "bottom": "minecraft:block/dirt", "side": "minecraft:block/grass/side" } }"#,
                ),
            ]);
            let m = l.resolve("minecraft:block/grass").unwrap();
            let tex: Vec<&str> = m.elements[0]
                .faces
                .iter()
                .map(|f| f.as_ref().unwrap().texture.as_str())
                .collect();
            assert_eq!(
                tex,
                [
                    "minecraft:block/dirt",
                    "minecraft:block/grass/top",
                    "minecraft:block/grass/side",
                    "minecraft:block/grass/side",
                    "minecraft:block/grass/side",
                    "minecraft:block/grass/side"
                ]
            );
        }
        {
            let l = lib(&[(
                "minecraft:block/thing",
                r##"{ "ambientocclusion": false, "renderlayer": 1, "textures": { "a": "#b", "b": "#a" },
                "elements": [{ "from": [2,0,4], "to": [14,8,12], "shade": false,
                  "rotation": { "origin": [8,8,8], "axis": "y", "angle": 45, "rescale": true },
                  "faces": { "north": { "texture": "#a", "rotation": 90 }, "up": { "texture": "#missing" } } }] }"##,
            )]);
            let m = l.resolve("minecraft:block/thing").unwrap();
            assert!(!m.ambient_occlusion);
            assert_eq!(m.render_layer, 1);
            let e = &m.elements[0];
            assert!(!e.shade);
            let r = e.rotation.as_ref().unwrap();
            assert_eq!((r.axis, r.angle, r.rescale), (1, 45.0, true));
            let north = e.faces[2].as_ref().unwrap();
            assert_eq!(north.uv, [2.0, 8.0, 14.0, 16.0]);
            assert_eq!(north.rotation, 90);
            // Cyclic alias and missing alias both fall back to the missing texture.
            assert_eq!(north.texture, MISSING_NAME);
            assert_eq!(e.faces[1].as_ref().unwrap().texture, MISSING_NAME);
            assert_eq!(e.faces[1].as_ref().unwrap().uv, [2.0, 4.0, 14.0, 12.0]);
            assert!(e.faces[0].is_none());
        }
        {
            let l = lib(&[
                ("minecraft:block/a", r#"{"parent":"block/b"}"#),
                ("minecraft:block/b", r#"{"parent":"block/a"}"#),
            ]);
            assert_eq!(l.chain("minecraft:block/a").len(), 2);
            assert!(l.resolve("minecraft:block/a").unwrap().elements.is_empty());
        }
    }

    #[test]
    fn malformed_pack_models_fail_only_when_the_dispatcher_reaches_them() {
        let mut parsed = ModelLibrary::default();
        parsed.insert_json("minecraft:block/unreadable".into(), b"{\"oops\":");
        parsed.insert_json("minecraft:block/unused".into(), b"{]");

        let mut registry = RegistryBundle::default();
        let binding = bta_core::registry::BlockModelBinding {
            block_id: 1,
            model_class: "BlockModelGeneric".into(),
            render_layer: 0,
            side_textures: Default::default(),
            json_model: Some("minecraft:block/stone".into()),
            meta_mask: 15,
            meta_variants: BTreeMap::new(),
            archetype: "cube".into(),
        };
        registry.block_models.push(binding);
        parsed.insert_json("minecraft:block/stone".into(), b"null");
        assert!(parsed.validate_dispatcher_models(&registry).is_ok());

        let mut parsed = ModelLibrary::default();
        parsed.insert_json("minecraft:block/unreadable".into(), b"{\"oops\":");
        parsed.insert_json(
            "minecraft:block/stone".into(),
            br#"{"parent":"block/unreadable","textures":{}}"#,
        );
        let failure = parsed
            .validate_dispatcher_models(&registry)
            .unwrap_err()
            .to_string();
        assert!(failure.contains("block/unreadable") && failure.contains("minecraft:block/stone"));
        registry.block_models[0].json_model = Some("minecraft:block/unreadable".into());
        assert!(parsed.validate_dispatcher_models(&registry).is_err());
    }

    #[test]
    fn lookup_is_indexed_by_block_and_meta() {
        use bta_core::registry::{BlockModelBinding, BlockVariantVisual};
        let l = lib(&[
            ("minecraft:block/block", BLOCK),
            ("minecraft:block/cube", CUBE),
            ("minecraft:block/cube_all", CUBE_ALL),
            (
                "minecraft:block/wool/white",
                r#"{ "parent": "block/cube_all", "textures": { "all": "block/wool/white" } }"#,
            ),
            (
                "minecraft:block/wool/red",
                r#"{ "parent": "block/cube_all", "textures": { "all": "block/wool/red" } }"#,
            ),
        ]);
        let models = l.resolve_all();
        let mut atlas = BlockTextureArray::default();
        for (i, n) in [
            MISSING_NAME,
            "minecraft:block/wool/white",
            "minecraft:block/wool/red",
        ]
        .iter()
        .enumerate()
        {
            atlas.name_to_layer.insert(n.to_string(), i as u16);
        }
        let none: [Option<String>; 6] = Default::default();
        let mut variants = BTreeMap::new();
        variants.insert(
            14u8,
            BlockVariantVisual {
                json_model: Some("minecraft:block/wool/red".into()),
                side_textures: none.clone(),
                rot_x: 0,
                rot_y: 0,
            },
        );
        let mut reg = RegistryBundle {
            block_models: vec![BlockModelBinding {
                block_id: 110,
                model_class: "BlockModelGenericWool".into(),
                render_layer: 0,
                side_textures: none,
                json_model: Some("minecraft:block/wool/white".into()),
                meta_mask: 15,
                meta_variants: variants,
                archetype: "cube".into(),
            }],
            ..Default::default()
        };
        for block_id in [713, 714] {
            reg.block_models.push(BlockModelBinding {
                block_id,
                model_class: "net.minecraft.client.render.block.model.BlockModelSignPainted".into(),
                archetype: "custom".into(),
                render_layer: 0,
                side_textures: Default::default(),
                json_model: None,
                meta_mask: 255,
                meta_variants: Default::default(),
            });
        }
        let lk = BlockVisualLookup::build(&reg, &models, &atlas);
        for id in [713, 714] {
            assert_eq!(lk.get(id, 0xf9).archetype, Archetype::Empty);
        }
        assert_eq!(lk.get(110, 0).side_layers, [1; 6]);
        assert_eq!(lk.get(110, 14).side_layers, [2; 6]);
        assert_eq!(lk.get(110, 30).side_layers, [2; 6]);
        assert_eq!(lk.get(110, 0).archetype, Archetype::Cube);
        assert_eq!(
            lk.model(lk.get(110, 14)).unwrap().id,
            "minecraft:block/wool/red"
        );
        assert_eq!(*lk.get(5000, 0), BlockVisual::EMPTY);
        assert_eq!(*lk.get(3, 0), BlockVisual::EMPTY);
    }
}
