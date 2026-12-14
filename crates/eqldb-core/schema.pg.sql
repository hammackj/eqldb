-- The site database, for PostgreSQL.
--
-- Generated once by translating what `store/schema.rs` and `store/migrate.rs`
-- had actually built -- `sqlite3 eqldb.sqlite .schema`, rather than a reading
-- of the code, so what is here is what the site was really running on 1 Sep
-- 2026. Verified against PostgreSQL 17.11: 72 tables, 138 indexes, no errors.
--
-- Since: `consider_levels` and `achievement_requirements`, which are the two
-- JSON columns unpacked into rows so that no query needs `json_each`. 74.
--
-- And 73 again, since `drop_zones` was retired. It held the same pairings as
-- `drop_places` with the server, mode and per-place counts dropped: projected
-- onto (contributor, item_key, npc_key, zone_key) the two covered exactly the
-- same 19,913 rows, with nothing on either side the other lacked. Two of its
-- seven columns were dead -- `zone_base` equalled `zone_key` in every row, and
-- `difficulty` was 0 in every row, which is what kept the per-tier loot filter
-- on creature pages from ever rendering. `pg::tests` counts the tables; keep
-- that number and this comment together.
--
-- It is a file rather than Rust that emits both dialects. One source of truth
-- was tempting and would have meant every future DDL change being written to
-- please two databases at once -- for a SQLite side that is on its way out.
-- This is honest about the direction: when the port lands, `schema.rs` and
-- `migrate.rs` go, and this stays.
--
-- What the translation had to change, in full:
--
--   INTEGER      -> BIGINT
--   REAL         -> DOUBLE PRECISION            8 columns
--   BLOB         -> BYTEA
--   PRAGMA ...   -> dropped                     journal_mode, foreign_keys,
--                                               user_version
--   fights.end   -> fights.ends_at              reserved word; the one
--                                               collision in 611 columns,
--                                               checked against
--                                               pg_get_keywords(). The
--                                               table went with the fight
--                                               feature on 13 Nov 2026.
--
-- And the FTS5 trigram index -- a virtual table, four shadow tables and three
-- sync triggers -- becomes the single GIN index at the foot of this file.
-- `spells_fts` was never full-text search: it was `tokenize='trigram'` over
-- one column, queried with MATCH, which is substring matching. Measured on
-- 74,000 spells, `name_key LIKE '%...%'` takes a Bitmap Index Scan.
--
-- Applied into a named schema, so `game` and `game_next` are the same DDL:
--     SET search_path TO game, public;
--
-- `public.gin_trgm_ops` is schema-qualified deliberately: pg_trgm is created
-- in public and the operator class is invisible from a bare search_path.

CREATE TABLE bundles (
                id           TEXT PRIMARY KEY,
                contributor  TEXT NOT NULL,
                generator    TEXT NOT NULL,
                generated_at BIGINT NOT NULL,
                ingested_at  BIGINT NOT NULL,
                note         TEXT NOT NULL
            );
CREATE TABLE logs (
                contributor TEXT NOT NULL,
                id          TEXT NOT NULL,
                character   TEXT NOT NULL,
                server      TEXT NOT NULL,
                bytes       BIGINT NOT NULL,
                last_seen   BIGINT NOT NULL,
                PRIMARY KEY (contributor, id)
            );
CREATE TABLE rulesets (
                id          TEXT PRIMARY KEY,
                display     TEXT NOT NULL,
                note        TEXT NOT NULL,
                random_loot BIGINT NOT NULL DEFAULT 0
            );
CREATE TABLE recipe_components (
                contributor TEXT NOT NULL,
                recipe_id   TEXT NOT NULL,
                item        TEXT NOT NULL,
                item_key    TEXT NOT NULL,
                qty         BIGINT NOT NULL,
                vendor      BIGINT NOT NULL, base_key TEXT NOT NULL DEFAULT '', tier BIGINT NOT NULL DEFAULT 0,
                PRIMARY KEY (contributor, recipe_id, item_key)
            );
CREATE TABLE recipe_tools (
                contributor TEXT NOT NULL,
                item_key    TEXT NOT NULL,
                PRIMARY KEY (contributor, item_key)
            );
-- The upload records -- contributor_tokens, uploaded_logs, uploaded_shots,
-- uploaded_bundles -- were here until EQLDB-179, empty: they live in
-- uploads/state.sqlite on the box that took the uploads (uploads::state), and
-- a rebuild would only ever have copied nothing over nothing.
CREATE TABLE drops (
                contributor TEXT NOT NULL,
                -- Both, deliberately. The RULESET is what pages group by,
                -- and it is the right unit: servers sharing rules see the same
                -- table, including the random-loot TLPs, which shuffle once
                -- per ruleset rather than once per server. Splitting them
                -- would halve the evidence behind every drop for nothing.
                -- The SERVER is kept for provenance -- a surprising drop can
                -- be traced back to the log that produced it, and a server
                -- filed under the wrong ruleset can be found and moved
                -- without re-collecting anything.
                server      TEXT NOT NULL DEFAULT '',
                ruleset     TEXT NOT NULL DEFAULT 'standard',
                item        TEXT NOT NULL,
                item_key    TEXT NOT NULL,
                npc         TEXT NOT NULL,
                npc_key     TEXT NOT NULL,
                zones       TEXT NOT NULL,
                looted      BIGINT NOT NULL,
                quantity    BIGINT NOT NULL,
                first_seen  BIGINT NOT NULL,
                last_seen   BIGINT NOT NULL, base_key TEXT NOT NULL DEFAULT '', tier BIGINT NOT NULL DEFAULT 0, grades TEXT NOT NULL DEFAULT '',
                PRIMARY KEY (contributor, server, item_key, npc_key)
            );
CREATE TABLE servers (
                server      TEXT NOT NULL,
                display     TEXT NOT NULL,
                ruleset     TEXT NOT NULL,
                client_ruleset TEXT NOT NULL DEFAULT '',
                expansion   TEXT NOT NULL DEFAULT '',
                true_box    BIGINT NOT NULL DEFAULT 0,
                all_access  BIGINT NOT NULL DEFAULT 0,
                random_loot BIGINT NOT NULL DEFAULT 0,
                free_trade  BIGINT NOT NULL DEFAULT 0,
                observed    BIGINT NOT NULL DEFAULT 0,
                -- Not contributor-keyed: which ruleset Mischief plays by is a
                -- fact about the game, not somebody's observation, and two
                -- contributors disagreeing about it would be a bug rather
                -- than evidence.
                PRIMARY KEY (server)
            );
CREATE TABLE expansions (
                name        TEXT NOT NULL,
                sort_order  BIGINT NOT NULL DEFAULT 0,
                PRIMARY KEY (name)
            );
CREATE TABLE expansion_zones (
                expansion   TEXT NOT NULL,
                zone        TEXT NOT NULL,
                -- Folded the same way every other zone name is, so a
                -- catalogue that says "Commonlands" can meet a log that says
                -- "West Commonlands" halfway.
                zone_key    TEXT NOT NULL,
                -- The expansion is part of the key because a zone can belong
                -- to more than one. Chardok and Veeshan's Peak shipped with
                -- Kunark and were revamped into later expansions, and both
                -- entries are true; keying on the zone alone silently kept
                -- whichever was written last.
                PRIMARY KEY (expansion, zone_key)
            );
CREATE TABLE kills (
                contributor TEXT NOT NULL,
                npc         TEXT NOT NULL,
                npc_key     TEXT NOT NULL,
                kills       BIGINT NOT NULL,
                PRIMARY KEY (contributor, npc_key)
            );
CREATE TABLE vendors (
                contributor TEXT NOT NULL,
                item        TEXT NOT NULL,
                item_key    TEXT NOT NULL,
                merchant    TEXT NOT NULL,
                merchant_key TEXT NOT NULL,
                zone        TEXT NOT NULL,
                unit_copper BIGINT NOT NULL,
                bought      BIGINT NOT NULL,
                -- Times the merchant stated the price without a sale. The
                -- same number a purchase establishes, gathered by clicking
                -- the item in their window instead of buying it.
                quoted      BIGINT NOT NULL DEFAULT 0,
                last_bought BIGINT NOT NULL, base_key TEXT NOT NULL DEFAULT '', tier BIGINT NOT NULL DEFAULT 0,
                PRIMARY KEY (contributor, item_key, merchant_key)
            );
CREATE TABLE creatures (
                contributor    TEXT NOT NULL,
                name           TEXT NOT NULL,
                name_key       TEXT NOT NULL,
                zone           TEXT NOT NULL,
                zone_key       TEXT NOT NULL,
                mode           TEXT NOT NULL,
                difficulty     BIGINT NOT NULL,
                kills          BIGINT NOT NULL,
                deaths_to_it   BIGINT NOT NULL,
                health_samples BIGINT NOT NULL,
                health_min     BIGINT NOT NULL,
                health_median  BIGINT NOT NULL,
                health_max     BIGINT NOT NULL,
                max_hit        BIGINT NOT NULL,
                first_seen     BIGINT NOT NULL,
                last_seen      BIGINT NOT NULL,
                PRIMARY KEY (contributor, zone_key, mode, difficulty, name_key)
            );
CREATE TABLE creature_melee (
                contributor TEXT NOT NULL,
                name_key    TEXT NOT NULL,
                zone_key    TEXT NOT NULL,
                mode        TEXT NOT NULL,
                difficulty  BIGINT NOT NULL,
                character   TEXT NOT NULL,
                level       BIGINT NOT NULL,
                stance      TEXT NOT NULL,
                swings      BIGINT NOT NULL,
                hits        BIGINT NOT NULL,
                misses      BIGINT NOT NULL,
                avoided     BIGINT NOT NULL,
                damage      BIGINT NOT NULL,
                max_hit     BIGINT NOT NULL,
                PRIMARY KEY (contributor, zone_key, mode, difficulty, name_key,
                             character, level, stance)
            );
-- What a creature cast, per spell (EQLDB-197): announced casts, direct
-- hits with their damage spread and element, and damage-over-time ticks.
-- Three different events, never summed -- a dragon's breath is never
-- announced and only lands. Keyed like creature_melee.
CREATE TABLE creature_casts (
                contributor  TEXT NOT NULL,
                name_key     TEXT NOT NULL,
                zone_key     TEXT NOT NULL,
                mode         TEXT NOT NULL,
                difficulty   BIGINT NOT NULL,
                spell        TEXT NOT NULL,
                spell_key    TEXT NOT NULL,
                casts        BIGINT NOT NULL,
                hits         BIGINT NOT NULL,
                damage_total BIGINT NOT NULL,
                damage_min   BIGINT NOT NULL,
                damage_max   BIGINT NOT NULL,
                element      TEXT NOT NULL DEFAULT '',
                ticks        BIGINT NOT NULL,
                tick_damage  BIGINT NOT NULL,
                PRIMARY KEY (contributor, zone_key, mode, difficulty, name_key, spell_key)
            );
CREATE TABLE recipes (
                contributor TEXT NOT NULL,
                id          TEXT NOT NULL,
                product     TEXT NOT NULL,
                product_key TEXT NOT NULL,
                skill       TEXT NOT NULL,
                skill_key   TEXT NOT NULL,
                yields      BIGINT,
                trivial     BIGINT,
                containers  TEXT NOT NULL,
                notes       TEXT NOT NULL,
                -- Whether the inputs are recorded at all. An absent list is
                -- not an empty one, and the page has to be able to say so.
                has_components BIGINT NOT NULL, product_base_key TEXT NOT NULL DEFAULT '', product_tier BIGINT NOT NULL DEFAULT 0,
                PRIMARY KEY (contributor, id)
            );
CREATE TABLE quests (
                contributor TEXT NOT NULL,
                name        TEXT NOT NULL,
                name_key    TEXT NOT NULL,
                giver       TEXT NOT NULL,
                zone        TEXT NOT NULL,
                zone_key    TEXT NOT NULL,
                classes     TEXT NOT NULL,
                start       TEXT NOT NULL,
                steps       TEXT NOT NULL,
                items       TEXT NOT NULL,
                reward      TEXT NOT NULL,
                notes       TEXT NOT NULL,
                dialogue    TEXT NOT NULL,
                source      TEXT NOT NULL,
                -- Whether the game tracks this as a task. A quest and a task
                -- are the same thing; older quests simply predate the system
                -- and are driven by talking to somebody instead.
                task        BIGINT NOT NULL DEFAULT 0,
                weekly      BIGINT NOT NULL DEFAULT 0,
                updated     BIGINT NOT NULL, achievement TEXT NOT NULL DEFAULT '', verified BIGINT NOT NULL DEFAULT 0, reward_coin TEXT NOT NULL DEFAULT '', reward_one_of TEXT NOT NULL DEFAULT '',
                PRIMARY KEY (contributor, name_key)
            );
CREATE TABLE quest_items (
                contributor TEXT NOT NULL,
                name_key    TEXT NOT NULL,
                item        TEXT NOT NULL,
                base_key    TEXT NOT NULL,
                PRIMARY KEY (contributor, name_key, base_key)
            );
CREATE TABLE published (
                kind    TEXT NOT NULL,
                key     TEXT NOT NULL,
                marked  BIGINT NOT NULL,
                PRIMARY KEY (kind, key)
            );
CREATE TABLE aa (
                contributor  TEXT NOT NULL,
                name         TEXT NOT NULL,
                name_key     TEXT NOT NULL,
                category     TEXT NOT NULL,
                class        TEXT NOT NULL,
                -- '|'-joined. The wiki tables an ability once per class that
                -- can buy it, but Quick Evacuation bought by a druid is the
                -- same ability a wizard buys; the classes are merged onto one
                -- row rather than one of them being dropped on the floor.
                ranks        BIGINT NOT NULL,
                -- JSON array of costs, nulls preserved: an unestablished rank
                -- price is not a free one, and flattening it to 0 would erase
                -- exactly the gaps observations can fill.
                costs        TEXT NOT NULL,
                description  TEXT NOT NULL,
                requirements TEXT NOT NULL,
                -- The game's own id, where a client dump supplied one. The
                -- wiki knows abilities only by name.
                ability_id   BIGINT,
                -- JSON array: what each rank does, in the client's words. The
                -- wiki has one sentence for the whole ability, and the
                -- difference between rank 1 and rank 4 is the point.
                rank_descriptions TEXT NOT NULL DEFAULT '[]', expansion TEXT NOT NULL DEFAULT '',
                PRIMARY KEY (contributor, name_key)
            );
CREATE TABLE aa_observed (
                contributor  TEXT NOT NULL,
                ability      TEXT NOT NULL,
                name_key     TEXT NOT NULL,
                rank         BIGINT NOT NULL,
                invested     BIGINT NOT NULL,
                observations BIGINT NOT NULL,
                PRIMARY KEY (contributor, name_key, rank, invested)
            );
CREATE TABLE item_facts (
                contributor  TEXT NOT NULL,
                item         TEXT NOT NULL,
                base_key     TEXT NOT NULL,
                tier         BIGINT NOT NULL,
                source       TEXT NOT NULL,
                evidence     TEXT NOT NULL,
                flags        TEXT NOT NULL,
                classes      TEXT NOT NULL,
                races        TEXT NOT NULL,
                slot         TEXT NOT NULL,
                size         TEXT NOT NULL,
                weight       DOUBLE PRECISION,
                skill        TEXT NOT NULL,
                base_dmg     BIGINT,
                delay        BIGINT,
                dmg_bon      BIGINT,
                ratio        DOUBLE PRECISION,
                effects      TEXT NOT NULL,
                note         TEXT NOT NULL,
                lore         TEXT NOT NULL DEFAULT '',
                value_copper BIGINT,
                -- Whether the client's "Unmodified" box was ticked. NULL for
                -- a reading taken before anybody recorded it, which is not
                -- the same as false.
                unmodified   BIGINT,
                -- Whether the item's window has a Lore tab. NULL where no
                -- tab row was read, which is not the same as false: "nobody
                -- has photographed the lore" and "there is no lore to
                -- photograph" want opposite things, and only this column can
                -- tell them apart. See `bundle::ItemFacts::has_lore_tab`.
                has_lore_tab BOOLEAN, server TEXT NOT NULL DEFAULT '', ruleset TEXT NOT NULL DEFAULT 'standard', level_needed TEXT NOT NULL DEFAULT '', description TEXT NOT NULL DEFAULT '', augment_slots TEXT NOT NULL DEFAULT '', converts_to TEXT NOT NULL DEFAULT '', value_text TEXT NOT NULL DEFAULT '', type_line TEXT NOT NULL DEFAULT '', upgradeable BIGINT, tier_progress TEXT NOT NULL DEFAULT '', tier_observed BIGINT, tier_note TEXT NOT NULL DEFAULT '', capacity BIGINT, size_capacity TEXT NOT NULL DEFAULT '', weight_reduction BIGINT, backstab_dmg BIGINT, fire_dmg BIGINT, cold_dmg BIGINT, range_to BIGINT, deities TEXT NOT NULL DEFAULT '', socket_note TEXT NOT NULL DEFAULT '', granted_effects TEXT NOT NULL DEFAULT '', container TEXT NOT NULL DEFAULT '',
                PRIMARY KEY (base_key, tier)
            );
CREATE TABLE item_augments (
                contributor TEXT NOT NULL,
                base_key    TEXT NOT NULL,
                tier        BIGINT NOT NULL,
                slot        TEXT NOT NULL,
                item        TEXT NOT NULL,
                -- The base item an exaltation is made from: "Golem Metal Wand
                -- (Exaltation)" links to Golem Metal Wand, because that is
                -- where the effect actually comes from.
                source_key  TEXT NOT NULL,
                PRIMARY KEY (base_key, tier, slot)
            );
CREATE TABLE item_facts_stats (
                contributor TEXT NOT NULL,
                base_key    TEXT NOT NULL,
                tier        BIGINT NOT NULL,
                name        TEXT NOT NULL,
                value       BIGINT NOT NULL,
                -- Nullable: a reading from a game without heroic stats has
                -- no answer here, which is not the same as +0.
                heroic      BIGINT,
                PRIMARY KEY (base_key, tier, name)
            );
CREATE TABLE faction_hits (
                contributor  TEXT NOT NULL,
                creature     TEXT NOT NULL,
                creature_key TEXT NOT NULL,
                -- Part of the key. The same name in two zones is usually two
                -- creatures with different faction tables, and merging them
                -- reports a creature that moves every faction either does.
                zone         TEXT NOT NULL DEFAULT '',
                zone_key     TEXT NOT NULL DEFAULT '',
                faction      TEXT NOT NULL,
                faction_key  TEXT NOT NULL,
                -- JSON array of {amount, times}: a hit that varies keeps both
                -- values rather than being averaged into one nobody got.
                adjustments  TEXT NOT NULL,
                kills        BIGINT NOT NULL,
                PRIMARY KEY (contributor, creature_key, zone_key, faction_key)
            );
CREATE TABLE turnins (
                contributor TEXT NOT NULL,
                npc         TEXT NOT NULL,
                npc_key     TEXT NOT NULL,
                item        TEXT NOT NULL,
                base_key    TEXT NOT NULL,
                faction     TEXT NOT NULL,
                faction_key TEXT NOT NULL,
                adjustments TEXT NOT NULL,
                -- How many items crossed, and in how many gestures. Kept
                -- apart because one offer of four hundred is not four hundred
                -- offers, and only the second is a count of anything.
                offered     BIGINT NOT NULL,
                handins     BIGINT NOT NULL,
                PRIMARY KEY (contributor, npc_key, base_key, faction_key)
            );
CREATE TABLE spells (
                id          BIGINT NOT NULL,
                name        TEXT NOT NULL,
                name_key    TEXT NOT NULL,
                -- Punctuation stripped. A fallback for matching an item name
                -- against a spell name when the two were transcribed by
                -- different hands, and only ever used where it is unique:
                -- it merges Frost Bolt with Frostbolt.
                loose_key   TEXT NOT NULL DEFAULT '',
                mana        BIGINT NOT NULL,
                range_      BIGINT NOT NULL,
                aoe_range   BIGINT NOT NULL,
                cast_ms     BIGINT NOT NULL,
                recovery_ms BIGINT NOT NULL,
                recast_ms   BIGINT NOT NULL,
                duration_formula BIGINT NOT NULL,
                duration_ticks   BIGINT NOT NULL,
                resist      BIGINT NOT NULL,
                target      BIGINT NOT NULL,
                skill       BIGINT NOT NULL,
                icon        BIGINT NOT NULL,
                gem_icon    BIGINT NOT NULL,
                description TEXT NOT NULL,
                -- JSON, because they are read back whole and never queried
                -- across: effect slots, reagents and the client's messages.
                effects     TEXT NOT NULL,
                reagents    TEXT NOT NULL,
                messages    TEXT NOT NULL,
                -- The lowest level any class can cast it at, and how many
                -- classes can. Denormalised so the list can sort and filter
                -- without opening every spell's class table.
                min_level   BIGINT NOT NULL,
                class_count BIGINT NOT NULL, upgrade_of BIGINT NOT NULL DEFAULT 0, recourse BIGINT NOT NULL DEFAULT 0, hate BIGINT NOT NULL DEFAULT 0, hit_number BIGINT NOT NULL DEFAULT 0, max_targets BIGINT NOT NULL DEFAULT 0, endurance BIGINT NOT NULL DEFAULT 0, discipline BIGINT NOT NULL DEFAULT 0, bonus_hate BIGINT NOT NULL DEFAULT 0, aoe_duration BIGINT NOT NULL DEFAULT 0, line TEXT NOT NULL DEFAULT '', expansion TEXT NOT NULL DEFAULT '', expansion_order BIGINT NOT NULL DEFAULT 0, obtainable BIGINT NOT NULL DEFAULT 1,
                PRIMARY KEY (id)
            );
CREATE TABLE spell_classes (
                id       BIGINT NOT NULL,
                class    TEXT NOT NULL,
                level    BIGINT NOT NULL,
                PRIMARY KEY (id, class)
            );
CREATE TABLE item_effects (
                contributor TEXT NOT NULL,
                item        TEXT NOT NULL,
                base_key    TEXT NOT NULL,
                tier        BIGINT NOT NULL,
                -- proc, click, charge, worn or focus.
                kind        TEXT NOT NULL,
                spell       TEXT NOT NULL,
                spell_key   TEXT NOT NULL,
                -- What the tooltip said after the name: a level requirement,
                -- a cast time, a cooldown. Verbatim.
                detail      TEXT NOT NULL,
                PRIMARY KEY (base_key, tier, kind, spell_key)
            );
CREATE TABLE item_ids (
                contributor  TEXT NOT NULL,
                item         TEXT NOT NULL,
                base_key     TEXT NOT NULL,
                item_id      BIGINT NOT NULL,
                grades_held  TEXT NOT NULL,
                -- Keyed on the id as well as the name: two items can share a
                -- display name, and collapsing them would invent one item
                -- where the game has two.
                PRIMARY KEY (base_key, item_id)
            );
CREATE TABLE markers (
                contributor  TEXT NOT NULL,
                name         TEXT NOT NULL,
                name_key     TEXT NOT NULL,
                -- The zone ARCHIVE, not the display name: two difficulty
                -- variants of a zone share one map, so the display name does
                -- not identify the picture a marker belongs on.
                zone_short   TEXT NOT NULL,
                x            DOUBLE PRECISION NOT NULL,
                y            DOUBLE PRECISION NOT NULL,
                z            DOUBLE PRECISION NOT NULL,
                kind         TEXT NOT NULL, role TEXT NOT NULL DEFAULT '',
                -- Position is part of the key. A zone holds several spawns
                -- sharing a name -- Befallen has five `a shadowknight`
                -- hundreds of units apart -- and keying on the name alone
                -- would keep one of them and silently drop the rest.
                PRIMARY KEY (contributor, zone_short, name_key, x, y)
            );
CREATE TABLE zone_shortnames (
                contributor  TEXT NOT NULL,
                zone         TEXT NOT NULL,
                zone_key     TEXT NOT NULL,
                zone_short   TEXT NOT NULL,
                PRIMARY KEY (contributor, zone_key)
            );
CREATE TABLE forage (
                contributor TEXT NOT NULL,
                zone        TEXT NOT NULL,
                zone_key    TEXT NOT NULL,
                -- Empty for the attempts that yielded nothing; see the SQLite
                -- schema for why the failures are rows and not a column.
                item        TEXT NOT NULL,
                item_key    TEXT NOT NULL,
                times       BIGINT NOT NULL,
                first_seen  BIGINT NOT NULL DEFAULT 0,
                last_seen   BIGINT NOT NULL DEFAULT 0,
                PRIMARY KEY (contributor, zone_key, item_key)
            );
CREATE TABLE considers (
                contributor  TEXT NOT NULL,
                creature     TEXT NOT NULL,
                creature_key TEXT NOT NULL,
                -- JSON array of {level, times}: a name can cover spawns at
                -- several levels and they are kept apart, not averaged.
                levels       TEXT NOT NULL,
                rare         BIGINT NOT NULL,
                considers    BIGINT NOT NULL, raid BIGINT NOT NULL DEFAULT 0,
                PRIMARY KEY (contributor, creature_key)
            );
CREATE TABLE achievements (
                contributor TEXT NOT NULL,
                name        TEXT NOT NULL,
                name_key    TEXT NOT NULL,
                -- Both empty for an achievement known only from the log line
                -- that announced it. A dump of the achievement window fills
                -- them in, and it lists the ones nobody has earned too.
                category    TEXT NOT NULL DEFAULT '',
                requirements TEXT NOT NULL DEFAULT '[]', window_order BIGINT NOT NULL DEFAULT -1,
                PRIMARY KEY (contributor, name_key)
            );
CREATE TABLE observed_recipes (
                contributor TEXT NOT NULL,
                product     TEXT NOT NULL,
                product_key TEXT NOT NULL,
                base_key    TEXT NOT NULL,
                skill       TEXT NOT NULL,
                skill_key   TEXT NOT NULL,
                basis       TEXT NOT NULL,
                combines    BIGINT NOT NULL,
                costed      BIGINT NOT NULL,
                successes   BIGINT NOT NULL,
                failures    BIGINT NOT NULL,
                unpriced    TEXT NOT NULL, skill_ups BIGINT NOT NULL DEFAULT 0,
                PRIMARY KEY (contributor, product_key, skill_key)
            );
CREATE TABLE observed_components (
                contributor TEXT NOT NULL,
                product_key TEXT NOT NULL,
                skill_key   TEXT NOT NULL,
                item        TEXT NOT NULL,
                item_key    TEXT NOT NULL,
                base_key    TEXT NOT NULL,
                per_combine DOUBLE PRECISION NOT NULL, seen_in BIGINT NOT NULL DEFAULT 0,
                PRIMARY KEY (contributor, product_key, skill_key, item_key)
            );
CREATE TABLE item_catalogue (
                 id          BIGINT NOT NULL,
                 name        TEXT NOT NULL,
                 name_key    TEXT NOT NULL,
                 base_key    TEXT NOT NULL,
                 lore        TEXT NOT NULL,
                 icon        BIGINT NOT NULL,
                 itemtype    BIGINT NOT NULL,
                 slots       BIGINT NOT NULL,
                 size        BIGINT NOT NULL,
                 -- Tenths of a stone, as the file writes it. The client
                 -- shows 7.2 for 72 and so does the page.
                 weight      BIGINT NOT NULL,
                 req_level   BIGINT NOT NULL,
                 rec_level   BIGINT NOT NULL,
                 classes     BIGINT NOT NULL,
                 races       BIGINT NOT NULL,
                 stack_size  BIGINT NOT NULL,
                 -- Two separate facts, not one stronger one. no_drop is the
                 -- standard-server rule; no_drop_fv says it holds on Firiona
                 -- Vie too, where the ruleset otherwise frees no-drop items.
                 no_drop     BIGINT NOT NULL,
                 no_drop_fv  BIGINT NOT NULL,
                 no_rent     BIGINT NOT NULL,
                 magic       BIGINT NOT NULL,
                 attunable   BIGINT NOT NULL,
                 prestige    BIGINT NOT NULL,
                 heirloom    BIGINT NOT NULL,
                 tradeskills BIGINT NOT NULL,
                 stats       TEXT NOT NULL,
                 effects     TEXT NOT NULL,
                 augslots    TEXT NOT NULL,
                 -- The collection's own attribution, carried rather than
                 -- stripped: a number is worth more when it can say who
                 -- established it and when.
                 submitter   TEXT NOT NULL,
                 verified    TEXT NOT NULL,
                 verified_by TEXT NOT NULL,
                 collected   TEXT NOT NULL,
                 source      TEXT NOT NULL,
                 PRIMARY KEY (id)
             );
CREATE TABLE item_catalogue_effects (
                 spell_id BIGINT NOT NULL,
                 base_key TEXT NOT NULL,
                 name     TEXT NOT NULL,
                 -- worn, click, proc, focus, scroll, bard.
                 kind     TEXT NOT NULL
             );
CREATE TABLE factions (
                 id       BIGINT NOT NULL,
                 name     TEXT NOT NULL,
                 name_key TEXT NOT NULL,
                 -- Where standing can go. Shown beside a value, because
                 -- 1,100 means little without the 2,000 it is out of.
                 floor    BIGINT NOT NULL,
                 ceiling  BIGINT NOT NULL,
                 category TEXT NOT NULL,
                 PRIMARY KEY (id)
             );
CREATE TABLE achievement_catalogue (
                 id          BIGINT NOT NULL,
                 name        TEXT NOT NULL,
                 name_key    TEXT NOT NULL,
                 description TEXT NOT NULL,
                 points      BIGINT NOT NULL,
                 category    TEXT NOT NULL,
                 -- JSON: the category and everything above it, so a page can
                 -- show where something sits without climbing the tree.
                 path        TEXT NOT NULL,
                 -- `path`'s first element, in a column of its own. Two queries
                 -- want only the root, one of them in the nav's census on
                 -- every page, and digging it out of the JSON at read time
                 -- could not use an index.
                 root        TEXT NOT NULL DEFAULT '',
                 PRIMARY KEY (id)
             );
CREATE TABLE achievement_steps (
                 achievement BIGINT NOT NULL,
                 -- Position within the achievement, assigned here. The
                 -- client's own index is not unique: Epic 1.0 numbers both
                 -- "Obtain Earthcaller" and "Obtain Swiftwind" as 1, being
                 -- different classes' epics under one achievement. Keying on
                 -- it dropped 225 real requirements without a word.
                 seq         BIGINT NOT NULL,
                 idx         BIGINT NOT NULL,
                 kind        TEXT NOT NULL,
                 value       BIGINT NOT NULL,
                 text        TEXT NOT NULL, optional BIGINT NOT NULL DEFAULT 0,
                 PRIMARY KEY (achievement, seq)
             );
CREATE TABLE character_snapshots (
                -- `GENERATED BY DEFAULT`, not a plain BIGINT. SQLite's
                -- `INTEGER PRIMARY KEY` is a rowid alias and assigns itself;
                -- PostgreSQL's BIGINT does not, so `load_profile` -- which
                -- inserts without an id and takes it back with RETURNING --
                -- failed here with a NOT NULL violation and worked on every
                -- SQLite test. It is the only table in either schema with
                -- this shape, which is why it went unnoticed: nothing else
                -- generates a key.
                --
                -- BY DEFAULT rather than ALWAYS so a copy (the retired
                -- `sqlite-to-pg.py --with-profiles`) can carry ids across. That path must
                -- `setval` the sequence afterwards or the next generated id
                -- collides; it is refused by default (HELD_BACK) and is for a
                -- private box.
                id            BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
                character     TEXT NOT NULL,
                character_key TEXT NOT NULL,
                -- Two servers can hold a Corwin and they are not the same
                -- character, so the server is part of the identity rather
                -- than a detail displayed beside it.
                server        TEXT NOT NULL,
                server_key    TEXT NOT NULL,
                taken_at      BIGINT NOT NULL,
                -- The class loadout in force: `WAR/BRD/SHM`. Empty when the
                -- parser history had nothing to say, which is a state the
                -- page shows rather than one that stops the load.
                build         TEXT NOT NULL DEFAULT '',
                -- How that build was arrived at, and how far off in seconds.
                -- A loadout read from an encounter running at the time and
                -- one read from the nearest level three days earlier are
                -- both useful and should not read alike.
                build_from    TEXT NOT NULL DEFAULT '',
                build_context TEXT NOT NULL DEFAULT '',
                build_away    BIGINT NOT NULL DEFAULT 0,
                level         BIGINT NOT NULL DEFAULT 0,
                source        TEXT NOT NULL DEFAULT '',
                UNIQUE (character_key, server_key, taken_at)
            );
CREATE TABLE character_gear (
                snapshot_id BIGINT NOT NULL
                    REFERENCES character_snapshots(id) ON DELETE CASCADE,
                -- The client's Location column, verbatim. What it means is
                -- decided on load, in `parse_slot`, so a location nobody has
                -- seen before is data that arrived rather than data that was
                -- dropped.
                slot        TEXT NOT NULL,
                -- The equipment slot it hangs off: `Chest` for both `Chest`
                -- and `Chest-Slot1`.
                slot_key    TEXT NOT NULL,
                worn        BIGINT NOT NULL,
                -- 0 for the item itself, 1..n for what is socketed into it.
                --
                -- This is the whole reason the Location column is kept. What
                -- the site knows is that Fangol drops the Fangol Exaltation;
-- what the character is actually wearing might be the
                -- Earthshaker Exaltation in the same item, and no amount of
                -- drop data can say which. Only the dump can, and only if
                -- the augment rows survive the import.
                aug         BIGINT NOT NULL DEFAULT 0,
                -- How many sockets the item has, from the dump's Slots
                -- column, so a half-augmented piece reads as one.
                slots       BIGINT NOT NULL DEFAULT 0,
                -- Position in the dump. A character wears two earrings and
                -- two rings, and the client writes `Ear` twice; without this
                -- the second one has no way to be a separate row.
                seq         BIGINT NOT NULL,
                item        TEXT NOT NULL,
                base_key    TEXT NOT NULL,
                grade       BIGINT NOT NULL DEFAULT 0,
                item_id     BIGINT,
                count       BIGINT NOT NULL DEFAULT 1,
                PRIMARY KEY (snapshot_id, seq)
            );
CREATE TABLE spell_grants (
                contributor  TEXT NOT NULL,
                spell        TEXT NOT NULL,
                spell_key    TEXT NOT NULL,
                id           BIGINT,
                level        BIGINT NOT NULL DEFAULT 0,
                observations BIGINT NOT NULL DEFAULT 0,
                PRIMARY KEY (contributor, spell_key, level)
            );
CREATE TABLE abilities (
                contributor   TEXT NOT NULL,
                name          TEXT NOT NULL,
                name_key      TEXT NOT NULL,
                tooltip_title TEXT NOT NULL DEFAULT '',
                category      TEXT NOT NULL DEFAULT '',
                classes       TEXT NOT NULL DEFAULT '',
                reuse_seconds BIGINT,
                reuse_text    TEXT NOT NULL DEFAULT '',
                reuse_column  TEXT NOT NULL DEFAULT '',
                description   TEXT NOT NULL DEFAULT '',
                macro_command TEXT NOT NULL DEFAULT '',
                note          TEXT NOT NULL DEFAULT '',
                PRIMARY KEY (contributor, name_key)
            );
CREATE TABLE skills_seen (
                contributor TEXT NOT NULL,
                skill       TEXT NOT NULL,
                skill_key   TEXT NOT NULL,
                at_least    BIGINT NOT NULL,
                PRIMARY KEY (contributor, skill_key)
            );
CREATE INDEX components_item ON recipe_components(item_key);
CREATE INDEX comps_base   ON recipe_components(base_key);
CREATE INDEX drops_item ON drops(ruleset, item_key);
CREATE INDEX drops_npc  ON drops(ruleset, npc_key);
CREATE INDEX expzone_exp
                ON expansion_zones(expansion);
CREATE INDEX vendors_item ON vendors(item_key);
CREATE INDEX creatures_name ON creatures(name_key);
-- The zone's display name rides along with the key `zone_names` groups on,
-- so that query is an index-only scan rather than a heap scan of all 6,036
-- creature rows for 61 groups. Leads with zone_key, so it also serves every
-- seek the narrower `creatures_zone` used to.
CREATE INDEX creatures_zone_name ON creatures(zone_key, zone);
CREATE INDEX melee_name ON creature_melee(name_key);
CREATE INDEX casts_name ON creature_casts(name_key);
CREATE INDEX recipes_product ON recipes(product_key);
CREATE INDEX recipes_skill   ON recipes(skill_key);
CREATE INDEX recipes_id      ON recipes(id);
CREATE INDEX quests_zone ON quests(zone_key);
CREATE INDEX quest_items_item ON quest_items(base_key);
CREATE INDEX aa_cat ON aa(category, class);
CREATE INDEX aa_obs_name ON aa_observed(name_key);
CREATE INDEX item_facts_item ON item_facts(base_key);
CREATE INDEX faction_by_npc ON faction_hits(creature_key);
CREATE INDEX faction_by_fac ON faction_hits(faction_key);
CREATE INDEX spells_name ON spells(name_key);
CREATE INDEX spell_class_lvl
                ON spell_classes(class, level);
CREATE INDEX item_effect_spell
                ON item_effects(spell_key);
CREATE INDEX item_effect_item
                ON item_effects(base_key);
CREATE INDEX turnin_by_npc ON turnins(npc_key);
CREATE INDEX turnin_by_item ON turnins(base_key);
CREATE INDEX turnin_by_fac ON turnins(faction_key);
CREATE INDEX item_ids_key ON item_ids(base_key);
CREATE INDEX markers_zone ON markers(zone_short);
CREATE INDEX markers_name ON markers(name_key);
CREATE INDEX zone_short_key
                ON zone_shortnames(zone_key);
CREATE INDEX consider_npc ON considers(creature_key);
CREATE INDEX forage_zone ON forage(zone_key);
CREATE INDEX forage_item ON forage(item_key);

CREATE TABLE consider_levels (
                contributor  TEXT NOT NULL,
                creature_key TEXT NOT NULL,
                level        BIGINT NOT NULL,
                times        BIGINT NOT NULL DEFAULT 0,
                PRIMARY KEY (contributor, creature_key, level)
);
CREATE INDEX consider_level_npc ON consider_levels(creature_key);

CREATE TABLE achievement_requirements (
                contributor TEXT NOT NULL,
                name_key    TEXT NOT NULL,
                seq         BIGINT NOT NULL,
                requirement TEXT NOT NULL,
                optional    BIGINT NOT NULL DEFAULT 0,
                PRIMARY KEY (contributor, name_key, seq)
);
CREATE INDEX achievement_req_key ON achievement_requirements(name_key);
CREATE INDEX obs_recipes_product ON observed_recipes(base_key);
CREATE INDEX obs_recipes_skill   ON observed_recipes(skill_key);
CREATE INDEX obs_comps_item ON observed_components(base_key);
CREATE INDEX spells_loose ON spells(loose_key);
CREATE INDEX spells_upgrade
                 ON spells(upgrade_of);
CREATE INDEX drops_base   ON drops(base_key);
CREATE INDEX vendors_base ON vendors(base_key);
CREATE INDEX recipes_base ON recipes(product_base_key);
CREATE INDEX spells_expansion
                 ON spells(expansion);
CREATE INDEX item_cat_key
                 ON item_catalogue(base_key);
CREATE INDEX item_cat_name
                 ON item_catalogue(name_key);
CREATE INDEX item_cat_fx
                 ON item_catalogue_effects(spell_id);
CREATE INDEX spells_line ON spells(line);
CREATE INDEX factions_name ON factions(name_key);
CREATE INDEX ach_cat
                 ON achievement_catalogue(category);
CREATE INDEX ach_name
                 ON achievement_catalogue(name_key);
CREATE INDEX spells_browse ON spells(
                 class_count,
                 (CASE WHEN min_level = 0 OR min_level >= 250 THEN 1 ELSE 0 END),
                 min_level DESC, name, id);
CREATE INDEX snapshots_who
                ON character_snapshots(character_key, server_key, taken_at DESC);
CREATE INDEX snapshots_build
                ON character_snapshots(build);
CREATE INDEX gear_item ON character_gear(base_key);
CREATE INDEX spell_grants_id ON spell_grants(id);
CREATE INDEX abilities_name ON abilities(name_key);
-- No triggers here. SQLite's three were the FTS5 ones that kept
-- `spells_fts` in step with `spells`; the GIN index above needs no such
-- help, so their bodies went and this is where they were.
CREATE TABLE log_progress (
                contributor TEXT NOT NULL,
                log_key     TEXT NOT NULL,
                name        TEXT NOT NULL,
                bytes       BIGINT NOT NULL,
                digest      TEXT NOT NULL,
                level       BIGINT NOT NULL DEFAULT 0,
                read_at     BIGINT NOT NULL,
                PRIMARY KEY (contributor, log_key)
            );
CREATE TABLE observed (
                contributor TEXT NOT NULL,
                -- 'log', 'shot', 'dump' -- or 'genesis' for the frozen
                -- baseline, which covers everything and names nothing.
                kind        TEXT NOT NULL,
                -- The log's prefix fingerprint, the shot's digest, or the
                -- dump's. Whatever identifies the evidence for its kind.
                key         TEXT NOT NULL,
                -- Half-open, so two adjacent spans share a number and do not
                -- overlap. Both zero for evidence with no extent.
                from_bytes  BIGINT NOT NULL DEFAULT 0,
                to_bytes    BIGINT NOT NULL DEFAULT 0,
                -- Which bundle asserted this, so a withdrawal knows what to
                -- undo. Not a foreign key: `bundles` is a record of ingests
                -- and a row may be pruned from it without the observation
                -- becoming untrue.
                bundle_id   TEXT NOT NULL,
                ingested_at BIGINT NOT NULL,
                PRIMARY KEY (contributor, kind, key, from_bytes)
            );
CREATE INDEX observed_bundle ON observed (bundle_id);
CREATE TABLE spawn_rules (
                contributor  TEXT NOT NULL,
                creature     TEXT NOT NULL,
                creature_key TEXT NOT NULL,
                -- 'timed', 'instanced', 'static' or 'unknown'. A kind rather
                -- than a duration because a raid target's weekly lockout is
                -- not a number of seconds and writing one would be false.
                kind         TEXT NOT NULL,
                -- Only where this creature differs from the game's ordinary
                -- timer. NULL means the default applies, NOT that nobody
                -- knows -- 'unknown' is a kind, so the two stay distinct.
                seconds      BIGINT,
                -- The weekday an instanced lockout resets on, 0 = Sunday.
                -- A day, not a duration: it does not reset a week after the
                -- kill, it resets on Tuesday.
                resets_weekday BIGINT,
                -- Kills allowed per day on top of the weekly one.
                daily_kills  BIGINT,
                -- How this was established. A row with nothing here is a
                -- claim nobody can check; see the note on eqlwiki in
                -- bundle::SpawnRule.
                evidence     TEXT NOT NULL DEFAULT '',
                note         TEXT NOT NULL DEFAULT '',
                PRIMARY KEY (contributor, creature_key)
            );
CREATE INDEX spawn_rule_npc ON spawn_rules(creature_key);
CREATE TABLE spawn_defaults (
                contributor TEXT NOT NULL PRIMARY KEY,
                seconds     BIGINT
            );
CREATE TABLE item_icons (
                contributor TEXT NOT NULL,
                item        TEXT NOT NULL,
                base_key    TEXT NOT NULL,
                icon        BIGINT NOT NULL,
                -- How well the window's icon matched, and how far clear of
                -- the runner-up. Kept so a wrong icon can be judged rather
                -- than merely noticed.
                score       DOUBLE PRECISION NOT NULL DEFAULT 0,
                gap         DOUBLE PRECISION NOT NULL DEFAULT 0,
                evidence    TEXT NOT NULL DEFAULT '',
                PRIMARY KEY (contributor, base_key)
            );
CREATE INDEX item_icons_key ON item_icons(base_key);
CREATE TABLE zone_roster (
                zone     TEXT NOT NULL,
                zone_key TEXT NOT NULL PRIMARY KEY,
                bestiary BIGINT NOT NULL DEFAULT 0
            , continent TEXT NOT NULL DEFAULT '');
CREATE TABLE faction_base (
                 faction BIGINT NOT NULL,
                 who     TEXT NOT NULL,
                 kind    TEXT NOT NULL,
                 adjust  BIGINT NOT NULL,
                 PRIMARY KEY (faction, who)
             );
CREATE TABLE item_expansion (
                base_key  TEXT NOT NULL,
                expansion TEXT NOT NULL,
                first_at  BIGINT NOT NULL DEFAULT 0,
                -- When this key first got item facts, as opposed to when the
                -- key first appeared. 0 no facts, -1 facts of unknown age,
                -- >0 the ingest that first brought them. See the same column
                -- in `store/schema.rs`, which is the other place this lives.
                facts_at  BIGINT NOT NULL DEFAULT 0,
                PRIMARY KEY (base_key)
            );
CREATE TABLE patches (
                label TEXT PRIMARY KEY, date TEXT NOT NULL, previous TEXT NOT NULL DEFAULT '',
                files_changed BIGINT NOT NULL DEFAULT 0,
                files_added BIGINT NOT NULL DEFAULT 0,
                files_removed BIGINT NOT NULL DEFAULT 0, files_local BIGINT NOT NULL DEFAULT 0,
                name TEXT NOT NULL DEFAULT '',
                -- The announcement, typed rather than derived. Only ever
                -- added: see the CASE in `ingest_patches`.
                notes TEXT NOT NULL DEFAULT '');
CREATE TABLE patch_spells (
                label TEXT NOT NULL, spell_id BIGINT NOT NULL,
                name TEXT NOT NULL DEFAULT '', kind TEXT NOT NULL,
                field TEXT NOT NULL DEFAULT '', said TEXT NOT NULL DEFAULT '',
                PRIMARY KEY (label, spell_id, kind, field));
CREATE INDEX patch_spells_by_spell
                ON patch_spells (spell_id);
CREATE TABLE creature_spots (
                contributor  TEXT NOT NULL,
                name         TEXT NOT NULL,
                name_key     TEXT NOT NULL,
                zone         TEXT NOT NULL DEFAULT '',
                zone_key     TEXT NOT NULL DEFAULT '',
                -- The archive, as `markers` uses: what a position is actually
                -- plotted against. A spot with none cannot reach a map, and is
                -- stored anyway -- the creature page can still say where it
                -- was, and a pairing may arrive later.
                zone_short   TEXT NOT NULL DEFAULT '',
                x            DOUBLE PRECISION NOT NULL,
                y            DOUBLE PRECISION NOT NULL,
                z            DOUBLE PRECISION NOT NULL DEFAULT 0,
                -- Seconds between the death and the reading. The row's whole
                -- reliability, carried to the page rather than thresholded
                -- here; see bundle::CreatureSpotRow.
                gap          BIGINT NOT NULL DEFAULT 0,
                -- When, so two readings at one position an hour apart stay two
                -- sightings of a spawn point. It is also what keeps this key
                -- from collapsing a repeat kill at the same spot into one row,
                -- which is the mistake `markers` makes deliberately and this
                -- table must not: several spawns is the answer, not noise.
                at           BIGINT NOT NULL DEFAULT 0,
                PRIMARY KEY (contributor, name_key, at, x, y)
            );
CREATE INDEX creature_spots_name
                ON creature_spots(name_key);
CREATE INDEX creature_spots_zone
                ON creature_spots(zone_short);
CREATE INDEX drops_npc_base ON drops(npc_key, base_key);
CREATE INDEX kills_npc ON kills(npc_key);
-- Partial, on exactly the filter `creature_names` applies: a name is in the
-- link dictionary only when it is its own key, which is how the forms that
-- carry an article -- "a kobold king", whose key has none -- are kept from
-- building a /npc/ URL that 404s. As a filter that is a replace, a lower and
-- a trim per row over the whole table; as an index predicate it is decided
-- once, when the row is written. The predicate is `sql_key`, and the copy in
-- store/migrate.rs is built by calling it.
CREATE INDEX kills_self_named ON kills(npc_key, npc)
    WHERE replace(lower(trim(npc)), '`', '''') = npc_key;
CREATE INDEX creatures_self_named ON creatures(name_key, name)
    WHERE replace(lower(trim(name)), '`', '''') = name_key;
CREATE TABLE item_flags (
                base_key   TEXT PRIMARY KEY,
                note       TEXT NOT NULL DEFAULT '',
                flagged_at BIGINT NOT NULL
            );
CREATE TABLE drop_places (
                contributor TEXT NOT NULL,
                server      TEXT NOT NULL,
                item_key    TEXT NOT NULL,
                base_key    TEXT NOT NULL,
                npc_key     TEXT NOT NULL,
                zone        TEXT NOT NULL,
                zone_key    TEXT NOT NULL,
                mode        TEXT NOT NULL,
                difficulty  BIGINT NOT NULL,
                looted      BIGINT NOT NULL,
                quantity    BIGINT NOT NULL,
                PRIMARY KEY (contributor, server, item_key, npc_key,
                             zone_key, mode, difficulty)
            );
CREATE INDEX drop_places_base ON drop_places(base_key);
CREATE INDEX drop_places_npc  ON drop_places(npc_key);
-- What drop_zones' key gave for free and this table's does not. drop_places
-- is keyed (contributor, server, ...) and no zone query constrains the
-- server, so the planner got one column of the key and scanned the rest.
-- zone_key leads so that one index serves all three shapes the zone pages
-- use: the four-column EXISTS, WHERE zone_key = $1, and GROUP BY zone_key.
CREATE INDEX drop_places_zone_pair ON drop_places(zone_key, contributor, item_key, npc_key);
-- Narrow and separate rather than a fifth column on the index above: with
-- `zone` appended there the planner priced the wider tuples above a seq scan
-- and stopped using it at all. This one exists so `zone_names` reads 25,500
-- rows of two columns from the index instead of the heap. 20ms to 12ms.
CREATE INDEX drop_places_zone_name ON drop_places(zone_key, zone);
CREATE TABLE raids (
                contributor TEXT NOT NULL,
                expansion   TEXT NOT NULL,
                sort_order  BIGINT NOT NULL DEFAULT 0,
                raid        TEXT NOT NULL,
                raid_key    TEXT NOT NULL,
                zone        TEXT NOT NULL,
                zone_key    TEXT NOT NULL,
                PRIMARY KEY (contributor, raid_key)
            );
CREATE TABLE raid_encounters (
                contributor TEXT NOT NULL,
                raid_key    TEXT NOT NULL,
                -- The bestiary's own spelling, so the join to `creatures`
                -- cannot silently miss. `Innoruuk, the Prince of Hate`, not
                -- `Innoruuk`.
                creature    TEXT NOT NULL,
                creature_key TEXT NOT NULL,
                seq         BIGINT NOT NULL,
                PRIMARY KEY (contributor, raid_key, creature_key)
            );
CREATE INDEX raid_enc_creature
                ON raid_encounters(creature_key);
-- One raid boss killed once, and how that attempt went: a record kept in
-- order to be published.
CREATE TABLE raid_kills (
                character   TEXT NOT NULL,
                server      TEXT NOT NULL,
                at          BIGINT NOT NULL,
                boss        TEXT NOT NULL,
                boss_key    TEXT NOT NULL,
                difficulty  BIGINT NOT NULL DEFAULT 0,
                solo        BIGINT NOT NULL DEFAULT 0,
                mode        TEXT NOT NULL DEFAULT '',
                zone        TEXT NOT NULL DEFAULT '',
                build       TEXT NOT NULL DEFAULT '',
                duration     BIGINT NOT NULL DEFAULT 0,
                parser_seconds BIGINT NOT NULL DEFAULT 0,
                your_damage  BIGINT NOT NULL DEFAULT 0,
                your_dps     DOUBLE PRECISION NOT NULL DEFAULT 0,
                enc_start    BIGINT NOT NULL DEFAULT 0,
                enc_end      BIGINT NOT NULL DEFAULT 0,
                enc_title    TEXT NOT NULL DEFAULT '',
                total_damage BIGINT NOT NULL DEFAULT 0,
                enc_kills    BIGINT NOT NULL DEFAULT 0,
                deaths       BIGINT NOT NULL DEFAULT 0,
                PRIMARY KEY (character, server, at, boss_key)
            );
CREATE INDEX raid_kills_boss
                ON raid_kills(boss_key, difficulty);
CREATE INDEX raid_kills_build
                ON raid_kills(build);
CREATE TABLE class_armor (
                contributor TEXT NOT NULL,
                class       TEXT NOT NULL,
                set_name    TEXT NOT NULL,
                set_key     TEXT NOT NULL,
                expansion   TEXT NOT NULL,
                sort_order  BIGINT NOT NULL DEFAULT 0,
                PRIMARY KEY (contributor, class, set_key)
            );
CREATE TABLE class_armor_slots (
                contributor TEXT NOT NULL,
                slot        TEXT NOT NULL,
                seq         BIGINT NOT NULL,
                PRIMARY KEY (contributor, slot)
            );
CREATE TABLE patch_files (
                label TEXT NOT NULL, path TEXT NOT NULL, kind TEXT NOT NULL,
                PRIMARY KEY (label, path, kind));
CREATE TABLE patch_strings (
                label TEXT NOT NULL, string_id BIGINT NOT NULL,
                kind TEXT NOT NULL,
                was TEXT NOT NULL DEFAULT '', now TEXT NOT NULL DEFAULT '',
                PRIMARY KEY (label, string_id, kind));
CREATE TABLE patch_dbstrings (
                 label TEXT NOT NULL, string_id BIGINT NOT NULL,
                 sub_id BIGINT NOT NULL,
                 kind TEXT NOT NULL,
                 was TEXT NOT NULL DEFAULT '', now TEXT NOT NULL DEFAULT '',
                 PRIMARY KEY (label, string_id, sub_id, kind));
CREATE TABLE patch_achievements (
                 label TEXT NOT NULL,
                 achievement_id BIGINT NOT NULL,
                 name TEXT NOT NULL DEFAULT '',
                 kind TEXT NOT NULL,
                 seq BIGINT NOT NULL DEFAULT 0,
                 field TEXT NOT NULL DEFAULT '',
                 was TEXT NOT NULL DEFAULT '', now TEXT NOT NULL DEFAULT '',
                 PRIMARY KEY (label, achievement_id, kind, seq));
CREATE INDEX patch_ach_id
                 ON patch_achievements(achievement_id);
CREATE INDEX spells_name_trgm ON spells USING gin (name_key public.gin_trgm_ops);

-- Since the translation: three tables the SQLite side grew and this file did
-- not. They are here because `the_two_schemas_hold_the_same_tables` compares
-- the two lists now instead of counting one of them -- `books`, `book_pages`
-- and `npc_notes` had each been live on the SQLite workstation for days while
-- every page that reads them answered 500 on production, and a count of 73
-- against a count of 73 said nothing was wrong.
CREATE TABLE books (
                contributor TEXT NOT NULL,
                title       TEXT NOT NULL,
                book_key    TEXT NOT NULL,
                PRIMARY KEY (contributor, book_key));
CREATE INDEX books_key ON books(book_key);
CREATE TABLE book_pages (
                contributor TEXT NOT NULL,
                book_key    TEXT NOT NULL,
                page        BIGINT NOT NULL DEFAULT 0,
                text        TEXT NOT NULL,
                evidence    TEXT NOT NULL DEFAULT '',
                -- Set by an editor on a page whose reading they could not
                -- settle (EQLDB-249): `Srettib` shown as unresolved rather
                -- than standing as quietly wrong. Only ever on a 'site' row.
                uncertain   BOOLEAN NOT NULL DEFAULT false,
                -- Set by an editor on a page in a language the reader could
                -- not read (EQLDB-183): the text stands as captured, and the
                -- page says it is untranslated. Only ever on a 'site' row.
                untranslated BOOLEAN NOT NULL DEFAULT false,
                PRIMARY KEY (contributor, book_key, page, text));
CREATE INDEX book_pages_book ON book_pages(book_key);
-- A numbered page is its number (EQLDB-249). Until 13 Nov a re-sent page
-- whose text had changed landed beside the old one, because the text was part
-- of the key; a corrected transcription then read as a disagreement with
-- itself. Unnumbered pages keep the text in their identity, since nothing
-- else tells two of them apart.
CREATE UNIQUE INDEX book_pages_numbered ON book_pages(contributor, book_key, page) WHERE page > 0;
-- What an editor says a book is (EQLDB-249). Written only by the site, as
-- the 'site' contributor; nothing in a bundle states any of it.
CREATE TABLE book_tags (
                contributor TEXT NOT NULL,
                book_key    TEXT NOT NULL,
                kind        TEXT NOT NULL DEFAULT '',
                tradeskill  TEXT NOT NULL DEFAULT '',
                expansion   TEXT NOT NULL DEFAULT '',
                obtainable  TEXT NOT NULL DEFAULT '',
                PRIMARY KEY (contributor, book_key));
-- A recipe a book teaches, and the page it is on (EQLDB-249). The join the
-- `Stated by NAME, page N` note convention could only make one way.
CREATE TABLE book_recipes (
                contributor TEXT NOT NULL,
                book_key    TEXT NOT NULL,
                product     TEXT NOT NULL,
                product_key TEXT NOT NULL,
                skill       TEXT NOT NULL DEFAULT '',
                page        BIGINT NOT NULL DEFAULT 0,
                PRIMARY KEY (contributor, book_key, product_key));
CREATE INDEX book_recipes_product ON book_recipes(product_key);
CREATE TABLE npc_notes (
                contributor TEXT NOT NULL,
                name        TEXT NOT NULL,
                name_key    TEXT NOT NULL,
                zone        TEXT NOT NULL,
                zone_key    TEXT NOT NULL,
                role        TEXT NOT NULL DEFAULT '',
                note        TEXT NOT NULL DEFAULT '',
                shots       TEXT NOT NULL DEFAULT '',
                updated     BIGINT NOT NULL,
                PRIMARY KEY (contributor, name_key, zone_key));
CREATE INDEX npc_notes_name ON npc_notes(name_key);
