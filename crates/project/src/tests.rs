use super::*;

fn temp(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "bpaint-project-{name}-{}.bpaint",
        std::process::id()
    ));
    let _ = fs::remove_file(&p);
    p
}

/// A gentle 8-bit hill whose heights land on whole blocks with `keep_range` 0 to 255.
fn hill(width: usize, height: usize) -> Heightmap {
    let mut values = Vec::new();
    for z in 0..height {
        for x in 0..width {
            let d = ((x as f32 - width as f32 / 2.0).powi(2)
                + (z as f32 - height as f32 / 2.0).powi(2))
            .sqrt();
            values.push((90.0 - d * 0.8).max(40.0).round());
        }
    }
    Heightmap::from_values(width, height, 255.0, values)
}

fn whole_block_import() -> terrain::Settings {
    terrain::Settings {
        name: "Hill".into(),
        min_y: 0,
        max_y: 255,
        keep_range: true,
        ..terrain::Settings::default()
    }
}

#[test]
fn columns_land_in_the_right_tile() {
    let mut p = Project::new(Settings::default());
    p.set_height(-1, -1, Some(70.0)).unwrap();
    p.set_height(128, 0, Some(64.5)).unwrap();
    assert_eq!(p.tile_keys(), vec![(-1, -1), (1, 0)]);
    assert_eq!(p.height(-1, -1).unwrap(), Some(70.0));
    assert_eq!(p.height(128, 0).unwrap(), Some(64.5));
    assert_eq!(p.height(129, 0).unwrap(), None, "same tile, still void");
    assert_eq!(p.height(500, 500).unwrap(), None, "no tile");
    // Clearing a column where there is no tile makes no tile.
    p.set_height(1000, 1000, None).unwrap();
    assert_eq!(p.tile_keys().len(), 2);
}

#[test]
fn undo_and_redo_whole_steps() {
    let mut p = Project::new(Settings::default());
    p.begin_edit("Ground");
    for x in 0..10 {
        p.set_height(x, 0, Some(64.0)).unwrap();
    }
    p.end_edit();
    p.begin_edit("Raise");
    p.set_height(3, 0, Some(70.0)).unwrap();
    p.set_height(200, 0, Some(80.0)).unwrap(); // a new tile in the same step
    p.end_edit();
    assert_eq!(p.undo_name(), Some("Raise"));

    assert!(p.undo().unwrap());
    assert_eq!(p.height(3, 0).unwrap(), Some(64.0));
    assert_eq!(p.height(200, 0).unwrap(), None);
    assert_eq!(p.tile_keys(), vec![(0, 0)], "the new tile went away");
    assert_eq!(p.redo_name(), Some("Raise"));

    assert!(p.redo().unwrap());
    assert_eq!(p.height(3, 0).unwrap(), Some(70.0));
    assert_eq!(p.height(200, 0).unwrap(), Some(80.0));

    assert!(p.undo().unwrap());
    assert!(p.undo().unwrap());
    assert_eq!(p.height(0, 0).unwrap(), None);
    assert!(!p.undo().unwrap(), "nothing left to undo");

    // A new step after an undo clears the redo list.
    assert!(p.redo().unwrap());
    p.begin_edit("Other");
    p.set_height(5, 5, Some(1.0)).unwrap();
    p.end_edit();
    assert_eq!(p.redo_name(), None);
    assert!(!p.redo().unwrap());
}

#[test]
fn a_step_that_changes_nothing_is_not_kept() {
    let mut p = Project::new(Settings::default());
    p.begin_edit("Nothing");
    p.end_edit();
    assert_eq!(p.undo_name(), None);
}

#[test]
fn layers_are_painted_and_undone() {
    let mut p = Project::new(Settings::default());
    let forest = p.add_layer("Forest");
    assert_eq!(p.add_layer("Forest"), forest, "same name, same layer");
    let sand = p.add_layer("Sand");
    assert_ne!(forest, sand);
    assert!(p.set_layer(0, 0, 99, 10).is_err(), "unknown layer");
    p.begin_edit("Paint");
    p.set_layer(-5, 7, forest, 200).unwrap();
    p.end_edit();
    assert_eq!(p.layer(-5, 7, forest).unwrap(), 200);
    assert_eq!(p.layer(-5, 7, sand).unwrap(), 0);
    p.undo().unwrap();
    assert_eq!(p.layer(-5, 7, forest).unwrap(), 0);
}

#[test]
fn undo_history_stays_inside_its_budget() {
    let mut p = Project::new(Settings::default());
    // About two tile copies fit.
    p.set_undo_budget(2 * (TILE * TILE * 4 + 16));
    for i in 0..5 {
        p.begin_edit(&format!("Step {i}"));
        p.set_height(i * 128, 0, Some(64.0)).unwrap();
        p.set_height(0, 0, Some(64.0 + i as f32)).unwrap();
        p.end_edit();
    }
    let mut undone = 0;
    while p.undo().unwrap() {
        undone += 1;
    }
    assert!(
        (1..5).contains(&undone),
        "oldest steps were dropped: {undone}"
    );
}

#[test]
fn save_open_and_load_tiles_only_when_used() {
    let path = temp("save");
    let mut p = Project::new(Settings {
        name: "Saved".into(),
        sea_level: 50,
        snow_line: Some(100),
        game_mode: Mode::Survival,
        caves: Caves::default(),
        beyond: bedrock::Beyond::Ocean,
        resources: crate::Resources {
            seed: 9,
            ..crate::Resources::default()
        },
    });
    let forest = p.add_layer("Forest");
    p.set_height(-300, 10, Some(66.25)).unwrap();
    p.set_height(5, 5, Some(70.0)).unwrap();
    p.set_layer(5, 5, forest, 128).unwrap();
    assert!(p.has_unsaved_changes());
    p.save(&path).unwrap();
    assert!(!p.has_unsaved_changes());

    let mut back = Project::open(&path).unwrap();
    assert_eq!(back.settings, p.settings);
    assert_eq!(back.layers(), p.layers());
    assert_eq!(back.tile_keys(), vec![(-3, 0), (0, 0)]);
    assert_eq!(back.loaded_tile_count(), 0, "nothing read yet");
    assert_eq!(back.height(5, 5).unwrap(), Some(70.0));
    assert_eq!(back.loaded_tile_count(), 1);
    assert_eq!(back.layer(5, 5, forest).unwrap(), 128);

    // Change one tile, save over the file: the unread tile is carried over as it was.
    back.set_height(6, 5, Some(71.0)).unwrap();
    back.save(&path).unwrap();
    let mut again = Project::open(&path).unwrap();
    assert_eq!(again.height(-300, 10).unwrap(), Some(66.25));
    assert_eq!(again.height(6, 5).unwrap(), Some(71.0));

    // Saved tiles can leave memory and come back.
    again.unload_saved_tiles();
    assert_eq!(again.loaded_tile_count(), 0);
    assert_eq!(again.height(5, 5).unwrap(), Some(70.0));
    assert!(!path.with_extension("bpaint-saving").exists());
    fs::remove_file(&path).unwrap();
}

#[test]
fn empty_tiles_are_not_saved() {
    let path = temp("empty");
    let mut p = Project::new(Settings::default());
    p.set_height(0, 0, Some(64.0)).unwrap();
    p.set_height(300, 0, Some(64.0)).unwrap();
    p.set_height(300, 0, None).unwrap();
    p.save(&path).unwrap();
    assert_eq!(Project::open(&path).unwrap().tile_keys(), vec![(0, 0)]);
    fs::remove_file(&path).unwrap();
}

#[test]
fn wrong_or_newer_files_are_refused() {
    let path = temp("bad");
    fs::write(&path, b"not a zip").unwrap();
    let err = Project::open(&path).err().unwrap().to_string();
    assert!(err.contains("not a Bedrock Painter project"), "{err}");

    let write_header = |json: &str| {
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        zip.start_file("project.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(json.as_bytes()).unwrap();
        zip.finish().unwrap();
    };
    let settings = r#""settings":{"name":"x","sea_level":62}"#;
    write_header(&format!(
        r#"{{"format":"{FORMAT}","version":{},{settings},"tiles":[]}}"#,
        VERSION + 1
    ));
    let err = Project::open(&path).err().unwrap().to_string();
    assert!(err.contains("newer version"), "{err}");

    write_header(&format!(
        r#"{{"format":"{FORMAT}","version":1,{settings},"tiles":[[0,0]]}}"#
    ));
    let err = Project::open(&path).err().unwrap().to_string();
    assert!(err.contains("missing tile 0 0"), "{err}");

    // Fields added in later versions are optional, so a short version 1 file opens.
    write_header(&format!(
        r#"{{"format":"{FORMAT}","version":1,{settings},"tiles":[]}}"#
    ));
    let p = Project::open(&path).unwrap();
    assert_eq!(p.settings.game_mode, Mode::Creative);
    fs::remove_file(&path).unwrap();
}

#[test]
fn a_project_exports_the_same_world_as_a_direct_import() {
    // 100 x 70 does not fill whole tiles or chunks, so void edges are tested too.
    let map = hill(100, 70);
    let import = whole_block_import();
    let (direct, direct_report) = terrain::generate(&map, &import).unwrap();

    let path = temp("export");
    let mut p = Project::from_heightmap(&map, &import).unwrap();
    p.save(&path).unwrap();
    let mut p = Project::open(&path).unwrap();
    let (world, report) = p.to_world().unwrap();
    fs::remove_file(&path).unwrap();

    assert_eq!(world.chunk_count(), direct.chunk_count());
    assert_eq!(world.bounds(), direct.bounds());
    assert_eq!(report.columns, 7000);
    assert_eq!(
        (
            report.water,
            report.beach,
            report.grass,
            report.cliff,
            report.snow
        ),
        (
            direct_report.water,
            direct_report.beach,
            direct_report.grass,
            direct_report.cliff,
            direct_report.snow
        )
    );
    assert_eq!(report.spawn, direct_report.spawn);
    let (x0, x1, z0, z1) = direct.bounds().unwrap();
    for x in x0..=x1 {
        for z in z0..=z1 {
            assert_eq!(world.top_y(x, z), direct.top_y(x, z), "column {x} {z}");
            if let Some(top) = direct.top_y(x, z) {
                for y in [top - 4, top - 1, top] {
                    let (a, b) = (world.get(x, y, z), direct.get(x, y, z));
                    assert_eq!(world.block(a), direct.block(b), "block {x} {y} {z}");
                }
            }
        }
    }
}

#[test]
fn imports_keep_fractions_of_a_block() {
    let map = Heightmap::from_values(2, 1, 65535.0, vec![0.0, 65535.0]);
    let import = terrain::Settings {
        min_y: 60,
        max_y: 61,
        ..terrain::Settings::default()
    };
    let mut p = Project::from_heightmap(&map, &import).unwrap();
    let resized = map.resized(4, 1);
    let mut q = Project::from_heightmap(&resized, &import).unwrap();
    assert_eq!(p.height(-1, 0).unwrap(), Some(60.0));
    assert_eq!(p.height(0, 0).unwrap(), Some(61.0));
    let mid = q.height(-1, 0).unwrap().unwrap();
    assert!(mid > 60.0 && mid < 61.0, "{mid}");
}

#[test]
fn fractional_heights_export_the_same_as_a_direct_import() {
    // The test island's heights fall between whole blocks, so rounding must match.
    let map = terrain::island::island(256, 5);
    let import = terrain::Settings::default();
    let (direct, _) = terrain::generate(&map, &import).unwrap();
    let mut p = Project::from_heightmap(&map, &import).unwrap();
    let (world, _) = p.to_world().unwrap();
    for x in -128..128 {
        for z in -128..128 {
            assert_eq!(world.top_y(x, z), direct.top_y(x, z), "column {x} {z}");
        }
    }
}

#[test]
fn add_ons_are_kept_painted_and_attached() {
    let path = temp("addons");
    let manifest = |name: &str, uuid: &str, kind: &str| {
        format!(
            r#"{{"format_version":2,"header":{{"name":"{name}","uuid":"{uuid}","version":[1,0,0]}},
            "modules":[{{"type":"{kind}","uuid":"m-{uuid}","version":[1,0,0]}}]}}"#
        )
    };
    let files = vec![
        (
            "bp/manifest.json".to_string(),
            manifest("Spells", "bbbb-1", "data").into_bytes(),
        ),
        (
            "bp/blocks/table.json".to_string(),
            br##"{"minecraft:block":{"description":{"identifier":"spell:table"},
            "components":{"minecraft:map_color":"#4e2870"}}}"##
                .to_vec(),
        ),
        (
            "rp/manifest.json".to_string(),
            manifest("Spell art", "rrrr-1", "resources").into_bytes(),
        ),
    ];
    let mut p = Project::new(Settings::default());
    let names = p.add_packs(addons::split_packs(files).unwrap()).unwrap();
    assert_eq!(names, vec!["Spells", "Spell art"]);
    assert_eq!(p.ground_type_count(), terrain::paint::TERRAINS.len() + 1);
    let table = (terrain::paint::TERRAINS.len() + 1) as u8;
    assert_eq!(p.ground_colour(table), Some([0x4e, 0x28, 0x70]));

    let ground = p.add_layer(paint::TERRAIN_LAYER);
    for x in 0..16 {
        for z in 0..16 {
            p.set_height(x, z, Some(70.0)).unwrap();
            p.set_layer(x, z, ground, table).unwrap();
        }
    }
    p.save(&path).unwrap();

    let mut back = Project::open(&path).unwrap();
    fs::remove_file(&path).unwrap();
    assert_eq!(back.packs().len(), 2);
    assert_eq!(back.ground_types()[0].name, "Table");
    let (world, report) = back.to_world().unwrap();
    assert_eq!(report.packs, 2);
    assert_eq!(world.packs.len(), 2);
    let dir = std::env::temp_dir().join(format!("bpaint-addon-world-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    world.save_folder(&dir).unwrap();
    let list = fs::read_to_string(dir.join("world_behavior_packs.json")).unwrap();
    assert!(list.contains("bbbb-1"), "{list}");
    assert!(
        dir.join("behavior_packs/bbbb_1_0_0/blocks/table.json")
            .exists()
    );
    assert!(dir.join("resource_packs/rrrr_1_0_0/manifest.json").exists());
    let found = bedrock::world::inspect(&dir).unwrap();
    assert!(format!("{found:?}").contains("spell:table"), "{found:?}");
    fs::remove_dir_all(&dir).unwrap();

    // With the add-on taken out, the painted ground still exports, as a bare name.
    back.remove_pack(0).unwrap();
    assert!(!back.ground_types()[0].present);
    assert_eq!(back.to_world().unwrap().0.packs.len(), 1);
}

#[test]
fn updating_a_world_rewrites_only_what_was_painted() {
    let mut p = Project::from_heightmap(&hill(128, 128), &whole_block_import()).unwrap();
    let oak = p.add_layer(terrain::paint::Feature::Oak.name());
    let plants = p.add_layer(terrain::paint::Feature::Plants.name());
    for x in 0..128 {
        for z in 0..128 {
            p.set_layer(x, z, oak, 120).unwrap();
            p.set_layer(x, z, plants, 200).unwrap();
        }
    }
    let dir = std::env::temp_dir().join(format!("bpaint-update-world-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let (world, _) = p.to_world().unwrap();
    let chunks = world.chunk_count();
    world.save_folder(&dir).unwrap();
    // Built again unchanged, trees and plants included, nothing differs.
    let report = p.to_world().unwrap().0.update_folder(&dir).unwrap();
    assert_eq!(
        report.written, 0,
        "the same project must build the same chunks"
    );
    assert_eq!(report.chunks, chunks);
    // Raise one corner: only the chunks there (and trees reaching over) are rewritten.
    for x in 0..10 {
        for z in 0..10 {
            p.set_height(x, z, Some(100.0)).unwrap();
        }
    }
    let report = p.to_world().unwrap().0.update_folder(&dir).unwrap();
    assert!(
        (1..=4).contains(&report.written),
        "{} chunks written",
        report.written
    );
    let found = bedrock::world::inspect(&dir).unwrap();
    assert!(found.contains("Chunks"), "{found}");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn painted_caves_are_carved_under_the_ground() {
    // No geodes, whose hollow middles would read as holes below.
    let mut settings = Settings::default();
    settings.resources.amounts.insert("geodes".into(), 0);
    let mut p = Project::flat(settings, 128, 128, 90.0).unwrap();
    let tunnels = p.add_layer(Cave::Tunnels.name());
    let chasms = p.add_layer(Cave::Chasms.name());
    let overhangs = p.add_layer(Cave::Overhangs.name());
    let oak = p.add_layer(Feature::Oak.name());
    // The flat map runs from -64 to 63 each way.
    for x in -64..64 {
        for z in -64..64 {
            p.set_layer(x, z, oak, 255).unwrap();
            if x < 0 {
                p.set_layer(x, z, tunnels, 255).unwrap();
                p.set_layer(x, z, chasms, 255).unwrap();
            } else if z < -48 {
                p.set_layer(x, z, overhangs, 255).unwrap();
            }
        }
    }
    let (world, report) = p.to_world().unwrap();
    assert!(report.cave_blocks > 10_000, "{}", report.cave_blocks);
    assert!(report.lava_blocks > 0);
    // Nothing is carved where no cave is painted, under the cover.
    for x in 6..64 {
        for z in -44..64 {
            for y in -63..=90 {
                assert_ne!(world.get(x, y, z), 0, "hole at {x} {y} {z}");
            }
        }
    }
    // Overhangs keep their roof: the top stays and a hollow is under it.
    let roofed = (0..64)
        .filter(|&x| world.get(x, 90, -56) != 0 && world.get(x, 80, -56) == 0)
        .count();
    assert!(roofed > 50, "{roofed}");
    // Chasms open the top in places, and no tree stands over them.
    let mut open = 0;
    for x in -64..0 {
        for z in -64..64 {
            if world.get(x, 90, z) == 0 {
                open += 1;
                assert_eq!(world.get(x, 91, z), 0, "something stands over a chasm");
            }
        }
    }
    assert!(open > 20, "{open}");
    // The pattern number moves the caves.
    p.settings.caves.seed = 2;
    assert_ne!(p.to_world().unwrap().1.cave_blocks, report.cave_blocks);
    // Saved and opened again, the settings stay.
    let path = temp("caves");
    p.save(&path).unwrap();
    let back = Project::open(&path).unwrap();
    fs::remove_file(&path).unwrap();
    assert_eq!(back.settings.caves.seed, 2);
}

/// A 20 x 6 x 40 hall: a stone floor and walls with a chest in it, long enough to cross
/// several strips of an export.
fn hall() -> Vec<u8> {
    use bedrock::nbt::Tag;
    let mut s = bedrock::Structure::new([20, 6, 40]);
    let stone = s.palette_id(&bedrock::blocks::stone());
    let air = s.palette_id(&bedrock::Block::air());
    let chest = s.palette_id(&bedrock::Block::new("chest"));
    for x in 0..20 {
        for z in 0..40 {
            s.set(x, 0, z, stone);
            for y in 1..6 {
                let wall = x == 0 || x == 19 || z == 0 || z == 39;
                s.set(x, y, z, if wall { stone } else { air });
            }
        }
    }
    s.set(5, 1, 17, chest);
    let i = s.index(5, 1, 17);
    s.block_entities
        .insert(i, vec![("id".into(), Tag::string("Chest"))]);
    s.to_bytes()
}

#[test]
fn an_export_in_strips_writes_the_same_world_as_in_one_piece() {
    let mut p = Project::from_heightmap(&hill(200, 150), &whole_block_import()).unwrap();
    let oak = p.add_layer(Feature::Oak.name());
    let plants = p.add_layer(Feature::Plants.name());
    let tunnels = p.add_layer(Cave::Tunnels.name());
    let ground = p.add_layer(paint::TERRAIN_LAYER);
    for x in -100..100 {
        for z in -75..75 {
            p.set_layer(x, z, oak, if x < 0 { 90 } else { 0 }).unwrap();
            p.set_layer(x, z, plants, 200).unwrap();
            p.set_layer(x, z, tunnels, if z > 20 { 255 } else { 0 })
                .unwrap();
            p.set_layer(x, z, ground, if (x + z) % 50 < 10 { 3 } else { 0 })
                .unwrap();
        }
    }
    let name = p.import_structure("Hall", hall()).unwrap();
    for (x, z, g) in [
        (-30, -5, Ground::Fill),
        (40, 31, Ground::AsIs),
        (10, -60, Ground::Fill),
    ] {
        p.place(Placement {
            id: 0,
            structure: name.clone(),
            x,
            z,
            turn: 1,
            mirror: false,
            ground: g,
            sink: 0,
            clear: true,
        })
        .unwrap();
    }
    // Your own objects, wide enough to reach across strips.
    let set = p.add_object_set("Halls", ObjectKind::Scatter).unwrap();
    p.add_object_variants(set, vec![("small hall".into(), hall())])
        .unwrap();
    let mut own = p.object_set(set).unwrap().clone();
    own.amount = 0.3;
    p.update_object_set(own).unwrap();
    let halls = p.add_layer(&objects::layer_name(set));
    for x in -100..100 {
        for z in -75..75 {
            p.set_layer(x, z, halls, if (-25..30).contains(&x) { 255 } else { 0 })
                .unwrap();
        }
    }
    let (whole, whole_report) = p.to_world().unwrap();
    assert!(whole_report.objects > 0, "{}", whole_report.objects);
    assert_eq!(whole_report.structures, 3);
    assert!(whole_report.trees > 20 && whole_report.cave_blocks > 0);

    let base = std::env::temp_dir().join(format!("bpaint-strips-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    whole.save_folder(&base.join("whole")).unwrap();
    let whole_record = bedrock::update::Record::read(&base.join("whole")).unwrap();
    for strip_chunks in [1, 30, 1_000_000] {
        let dir = base.join(format!("strips-{strip_chunks}"));
        let mut shares = Vec::new();
        let done = p
            .export_in_strips(bedrock::Target::Folder(dir.clone()), strip_chunks, |s| {
                shares.push(s)
            })
            .unwrap();
        let record = bedrock::update::Record::read(&dir).unwrap();
        assert_eq!(record.chunks, whole_record.chunks, "{strip_chunks}");
        assert_eq!(done.finished.chunks, whole.chunk_count());
        assert_eq!(
            format!("{:?}", done.report),
            format!("{whole_report:?}"),
            "{strip_chunks}"
        );
        assert_eq!(shares.last(), Some(&1.0));
        assert!(shares.windows(2).all(|w| w[0] < w[1]));
        if strip_chunks == 1 {
            assert!(shares.len() > 8);
        }
        assert_eq!(
            bedrock::world::inspect(&dir).unwrap(),
            bedrock::world::inspect(&base.join("whole")).unwrap()
        );
    }

    // An update in strips of an unchanged world writes nothing; a .mcworld unzips the same.
    let update = p
        .export_in_strips(bedrock::Target::Update(base.join("whole")), 30, |_| {})
        .unwrap();
    let report = update.finished.update.unwrap();
    assert_eq!((report.written, report.removed), (0, 0));
    assert!(report.had_record);
    let file = base.join("w.mcworld");
    p.export(bedrock::Target::Mcworld(file.clone()), |_| {})
        .unwrap();
    assert!(file.is_file() && !base.join("w.mcworld-staging").exists());
    fs::remove_dir_all(&base).unwrap();
}

#[test]
fn a_failed_export_leaves_nothing_behind() {
    let p = Project::new(Settings::default());
    let mut p = p;
    let dir = std::env::temp_dir().join(format!("bpaint-empty-export-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    assert!(
        p.export(bedrock::Target::Folder(dir.clone()), |_| {})
            .is_err()
    );
    assert!(!dir.exists());
}

#[test]
fn what_lies_beyond_the_map_reads_as_the_void_in_older_projects() {
    let old: Settings =
        serde_json::from_str(r#"{"name":"Old","sea_level":62,"game_mode":"creative"}"#).unwrap();
    assert_eq!(old.beyond, bedrock::Beyond::Void);
    let ocean = Settings {
        beyond: bedrock::Beyond::Ocean,
        ..Settings::default()
    };
    let text = serde_json::to_string(&ocean).unwrap();
    assert!(text.contains(r#""beyond":"ocean""#), "{text}");
    let back: Settings = serde_json::from_str(&text).unwrap();
    assert_eq!(back.beyond, bedrock::Beyond::Ocean);
    assert_eq!(
        ocean.beyond,
        Project::new(ocean.clone()).export_settings().beyond
    );
}

#[test]
fn a_generated_project_holds_the_landscape_centred_on_the_middle() {
    let land = terrain::landscape::Landscape {
        width: 200,
        length: 150,
        ..Default::default()
    };
    let mut p = Project::generated(Settings::default(), &land).unwrap();
    // Column (0, 0) of the landscape is the map's top left corner, at x -100, z -75.
    let h = p.height(-100, -75).unwrap().unwrap();
    assert!((h - land.height(0.5, 0.5)).abs() < 0.01, "{h}");
    let h = p.height(99, 74).unwrap().unwrap();
    assert!((h - land.height(199.5, 149.5)).abs() < 0.01, "{h}");
    assert_eq!(p.height(100, 0).unwrap(), None);
    assert_eq!(p.height(0, -76).unwrap(), None);
    let bad = terrain::landscape::Landscape {
        sea_level: 300,
        ..land
    };
    assert!(Project::generated(Settings::default(), &bad).is_err());
}

#[test]
fn a_saved_heightmap_brings_the_same_ground_back() {
    let mut p = Project::from_heightmap(&hill(150, 90), &whole_block_import()).unwrap();
    p.set_height(3, 4, Some(97.25)).unwrap();
    let png = temp("heightmap").with_extension("png");
    let (lo, hi) = p.save_heightmap(&png).unwrap();
    assert_eq!((lo, hi), (40, 98));
    let map = Heightmap::load_png(&png).unwrap();
    // Cropped to the ground, not the 256 x 128 export area.
    assert_eq!((map.width, map.height), (150, 90));
    let again = terrain::Settings {
        min_y: lo,
        max_y: hi,
        ..whole_block_import()
    };
    let mut back = Project::from_heightmap(&map, &again).unwrap();
    for (x, z) in [(-75, -45), (0, 0), (3, 4), (74, 44), (-20, 30)] {
        let (a, b) = (
            p.height(x, z).unwrap().unwrap(),
            back.height(x, z).unwrap().unwrap(),
        );
        assert!((a - b).abs() < 1.0 / 256.0, "{x} {z}: {a} {b}");
    }
    let _ = fs::remove_file(png);
}

#[test]
fn caves_end_in_lakes_of_water_and_lava() {
    let mut settings = Settings::default();
    settings.caves.everywhere = [255, 255, 0, 0];
    settings.caves.lakes = 100;
    let mut p = Project::flat(settings, 160, 160, 90.0).unwrap();
    let (world, report) = p.to_world().unwrap();
    assert!(report.water_blocks > 200, "{}", report.water_blocks);
    assert!(report.lava_blocks > 0);
    let mut water = 0;
    for x in -80..80 {
        for z in -80..80 {
            for y in -60..90 {
                if world.block(world.get(x, y, z)).name == "minecraft:water" {
                    water += 1;
                    assert!(y <= 45, "lakes stay low: {y}");
                }
            }
        }
    }
    assert!(water > 200, "{water}");
    // Old project files had a water height instead: they get the usual lakes.
    let old: crate::Caves =
        serde_json::from_str(r#"{"seed":1,"lowest":-58,"water_below":30}"#).unwrap();
    assert_eq!(old.lakes, terrain::caves::CaveSettings::default().lakes);
}

#[test]
fn exports_get_ores_and_painting_makes_a_place_richer_or_poorer() {
    use crate::paint::{PaintDab, RESOURCES_LAYER};
    let mut p = Project::flat(Settings::default(), 160, 160, 90.0).unwrap();
    let (world, report) = p.to_world().unwrap();
    assert!(
        report.ore_blocks > 2000 && report.diamonds > 0,
        "{report:?}"
    );
    assert_eq!(
        world.block(world.get(10, -40, 10)).name,
        "minecraft:deepslate"
    );
    let count = |world: &bedrock::World, x0: i32| {
        let mut n = 0;
        for x in x0..x0 + 32 {
            for z in -24..24 {
                for y in -60..80 {
                    n += usize::from(world.block(world.get(x, y, z)).name.ends_with("_ore"));
                }
            }
        }
        n
    };
    let (west, east) = (count(&world, -56), count(&world, 24));

    // More in the west, none in the east, then erase part of it back to the map's amount.
    let square = crate::Shape {
        outline: crate::Outline::Square,
        fade: crate::Fade::Hard,
        angle: 0.0,
    };
    let dab = |x: f32, more: bool, erase: bool| PaintDab {
        paint: Paint::Resources(more),
        x,
        z: 0.0,
        radius: 40.0,

        strength: 1.0,
        density: 1.0,
        erase,
    };
    p.apply_shaped_paint_dab(&dab(-40.0, true, false), &square)
        .unwrap();
    p.apply_shaped_paint_dab(&dab(40.0, false, false), &square)
        .unwrap();
    assert_eq!(p.paint_at(-40, 0, RESOURCES_LAYER).unwrap(), 255);
    assert_eq!(p.paint_at(40, 0, RESOURCES_LAYER).unwrap(), 1);
    let (painted, _) = p.to_world().unwrap();
    assert!(
        count(&painted, -56) > west * 2,
        "{} vs {west}",
        count(&painted, -56)
    );
    assert!(
        count(&painted, 24) < east / 10,
        "{} vs {east}",
        count(&painted, 24)
    );
    p.apply_shaped_paint_dab(&dab(40.0, true, true), &square)
        .unwrap();
    assert_eq!(
        p.paint_at(40, 0, RESOURCES_LAYER).unwrap(),
        0,
        "erased back to unpainted"
    );

    // No resources at all, and old project files get the game's amounts.
    let mut s = Settings::default();
    s.resources.amounts.values_mut().for_each(|a| *a = 0);
    s.resources.deepslate = false;
    let mut none = Project::flat(s, 64, 64, 90.0).unwrap();
    let (w, report) = none.to_world().unwrap();
    assert_eq!(report.ore_blocks, 0);
    assert_eq!(w.block(w.get(0, -40, 0)).name, "minecraft:stone");
    let old: Settings = serde_json::from_str(r#"{"name":"old","sea_level":62}"#).unwrap();
    assert_eq!(old.resources, crate::Resources::default());
}

#[test]
fn an_exported_world_opens_back_as_the_same_land() {
    let mut p = Project::from_heightmap(&hill(160, 120), &whole_block_import()).unwrap();
    let oak = p.add_layer(Feature::Oak.name());
    let plants = p.add_layer(Feature::Plants.name());
    let ground = p.add_layer(paint::TERRAIN_LAYER);
    let biome = p.add_layer(paint::BIOME_LAYER);
    let sand = 1 + terrain::paint::TERRAINS
        .iter()
        .position(|t| t.name == "Sand")
        .unwrap() as u8;
    let desert = 1 + terrain::paint::BIOMES
        .iter()
        .position(|b| b.name == "Desert")
        .unwrap() as u8;
    for x in -80..80 {
        for z in -60..60 {
            p.set_layer(x, z, oak, if x < -10 { 120 } else { 0 })
                .unwrap();
            p.set_layer(x, z, plants, 200).unwrap();
            if x > 30 {
                p.set_layer(x, z, ground, sand).unwrap();
                p.set_layer(x, z, biome, desert).unwrap();
            }
        }
    }
    let base = std::env::temp_dir().join(format!("bpaint-open-world-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();
    let file = base.join("hill.mcworld");
    let exported = p
        .export(bedrock::Target::Mcworld(file.clone()), |_| {})
        .unwrap();
    assert!(exported.report.trees > 20);

    for path in [
        file.clone(),
        base.join("folder"),
        base.join("folder/level.dat"),
    ] {
        if path.ends_with("folder") {
            p.export(bedrock::Target::Folder(path.clone()), |_| {})
                .unwrap();
        }
        let (mut back, opened) = open_world::open_world(&path).unwrap();
        assert_eq!(opened.name, "Hill", "{path:?}");
        assert_eq!(opened.sea_level, 62, "{opened:?}");
        assert_eq!(opened.columns, 160 * 120, "{opened:?}");
        assert!(
            opened.water_columns > 1000 && opened.covered_columns > 100,
            "{opened:?}"
        );
        let back_ground = back.layer_id(paint::TERRAIN_LAYER).unwrap();
        let back_biome = back.layer_id(paint::BIOME_LAYER).unwrap();
        // Trees and plants are looked through: every column has the ground it was given.
        for x in (-80..80).step_by(7) {
            for z in (-60..60).step_by(5) {
                let was = terrain::generate::to_block(terrain::generate::to_steps(
                    p.height(x, z).unwrap().unwrap(),
                ));
                assert_eq!(back.height(x, z).unwrap(), Some(was as f32), "{x} {z}");
                if x > 30 && was > 64 {
                    assert_eq!(back.layer(x, z, back_ground).unwrap(), sand, "{x} {z}");
                    assert_eq!(back.layer(x, z, back_biome).unwrap(), desert, "{x} {z}");
                }
            }
        }
        // Outside the opened land there is nothing, and the game makes its own.
        assert_eq!(back.height(200, 0).unwrap(), None);
        assert_eq!(back.settings.beyond, bedrock::Beyond::Normal);
        // Exporting it again gives the same ground.
        let (world, _) = back.to_world().unwrap();
        for (x, z) in [(0, 0), (-20, 15), (25, 5), (10, -30)] {
            assert_eq!(
                world.top_y(x, z),
                back.height(x, z).unwrap().map(|h| h as i32)
            );
        }
    }
    // Nothing is left behind from unpacking the .mcworld.
    let left = fs::read_dir(std::env::temp_dir())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(&format!("bedrock-painter-open-{}-", std::process::id()))
        })
        .count();
    assert_eq!(left, 0);
    assert!(open_world::open_world(&base.join("nothing.zip")).is_err());
    fs::write(base.join("not.zip"), b"hello").unwrap();
    assert!(open_world::open_world(&base.join("not.zip")).is_err());
    fs::remove_dir_all(&base).unwrap();
}
