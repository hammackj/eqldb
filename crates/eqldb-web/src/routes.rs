//! Every route the site answers, and the middleware every response passes
//! through. Moved out of main.rs's `run` by EQLDB-204.

use super::*;

/// The whole site, ready to serve: routes, body limits, and the layers that
/// every response goes through, in the order they apply.
pub(crate) fn router(app: App) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/about", get(about))
        .route("/account", get(account_page))
        // Issuing a token is a form like any other, so it shares the body
        // limit the password routes take: nothing here needs 2 MiB, and the
        // page renders a secret, so a body that size is a mistake either way.
        .route(
            "/admin/tokens",
            get(tokens_page)
                .post(token_act)
                .layer(axum::extract::DefaultBodyLimit::max(FORM_BYTES)),
        )
        // The two routes that carry a password, and the only two where an
        // oversized body reaches Argon2. `Site::sign_in` bounds the
        // credentials themselves; this refuses the body before axum
        // allocates it, which the extractor otherwise would at its 2 MiB
        // default. A username, two passwords and a CSRF token do not need
        // 8 KiB, let alone two megabytes.
        .route(
            "/account/password",
            axum::routing::post(do_password)
                .layer(axum::extract::DefaultBodyLimit::max(FORM_BYTES)),
        )
        .route(
            "/login",
            axum::routing::post(do_login).layer(axum::extract::DefaultBodyLimit::max(FORM_BYTES)),
        )
        .route("/logout", axum::routing::post(do_logout))
        .route("/upload", get(upload))
        .route("/quest/{name}/{action}", axum::routing::post(quest_mark))
        .route("/item/{name}/flag", axum::routing::post(item_flag))
        .route("/item/{name}/book-page", axum::routing::post(book_page))
        .route("/item/{name}/book-tags", axum::routing::post(book_tags))
        .route("/item/{name}/book-recipe", axum::routing::post(book_recipe))
        .route("/admin", get(admin_page))
        .route("/admin/flagged", get(flagged))
        .route("/admin/item-tags", get(item_tags).post(mark_item_tag))
        .route("/admin/item-icon", axum::routing::post(pick_item_icon))
        .route("/admin/item-icons", get(item_icons))
        .route(
            "/admin/recipe-builder",
            get(recipe_builder).post(state_recipe),
        )
        .route("/admin/quest-builder", get(quest_builder).post(state_quest))
        .route("/admin/npc-editor", get(npc_editor).post(state_npc))
        .route("/admin/recipes", get(recipe_review).post(recipe_mark))
        // The item review queue. `/admin/reviews/prompt` is a static segment
        // and `/admin/reviews/{id}` a parameter, and the router prefers the
        // static one whatever order they are declared in -- but they are
        // declared in this order anyway, because a reader should not have to
        // know that.
        .route("/admin/bundles", get(bundle_queue))
        .route(
            "/admin/bundles/{who}/{id}",
            get(bundle_one)
                .post(bundle_decide)
                .layer(axum::extract::DefaultBodyLimit::max(FORM_BYTES)),
        )
        .route("/admin/reviews", get(review_queue))
        .route("/admin/reviews/prompt", get(review_prompt))
        .route("/admin/reviews/{id}", get(review_one).post(review_act))
        .route("/admin/reviews/{key}/crop", get(review_crop))
        // Where the editing pages used to be.
        //
        // Eleven of them sat at the top level beside `/items` and `/spells`,
        // which put a page only three people can open in the same namespace
        // as the ones the site exists to serve. They are all under `/admin`
        // now, and these send the old address to the new one.
        //
        // 308 rather than 301: it preserves the method, and four of these
        // are `POST` targets that a form somewhere might still name. A 301
        // turns a POST into a GET, so the form would silently lose its body
        // and the write would look like a page load.
        //
        // Permanent, so a browser caches it. That is the right answer for a
        // move that is not going to be undone --- and if it ever is, the
        // pages are editor-gated and the audience is small enough to tell.
        .merge(moved_under_admin())
        .route("/robots.txt", get(robots))
        .route("/static/app.css", get(css))
        .route("/static/spells/{family}/{file}", get(spell_icon_sheet))
        .route("/static/items/{file}", get(item_icon_sheet))
        .route("/og/item/{file}", get(og_item_icon))
        .route("/static/creatures/{file}", get(creature_portrait))
        .route("/static/spell-models/{file}", get(spell_model))
        .route("/static/patch-media/{label}/{file}", get(patch_media_file))
        .route("/npc-shot/{key}", get(npc_shot))
        .route("/search", get(search))
        .route("/expansions", get(expansion_list))
        .route("/expansion/{name}", get(expansion))
        .route("/zones", get(zone_list))
        .route("/characters", get(character_list))
        .route("/character/{server}/{name}", get(character))
        .route("/skills", get(skill_list))
        // Answers to the skills lock rather than a lock of its own. An
        // ability is skills-adjacent and there is no sense in releasing one
        // without the other.
        .route("/abilities", get(ability_list))
        .route("/skill/{name}", get(skill))
        .route("/ability/{name}", get(ability))
        .route("/tradeskills", get(tradeskill_list))
        .route("/items", get(item_list))
        .route("/books", get(book_list))
        .route("/best-in-slot", get(best_in_slot))
        .route("/focus", get(focus_items))
        .route("/focus-effects", get(focus_catalog))
        .route("/focus-effect/{slug}", get(focus_effect))
        .route("/clickies", get(click_items))
        .route("/class-armor", get(class_armor))
        .route("/raids", get(raids))
        .route("/raids/leaderboard", get(raid_leaderboard))
        .route("/raid-kill/{server}/{name}/{at}", get(raid_kill))
        .route("/admin/raids", get(raid_review).post(raid_mark))
        .route("/admin/raid-builder", get(raid_builder).post(state_raid))
        .route("/npcs", get(creature_list))
        .route("/item/{name}", get(item))
        .route("/npc/{name}", get(creature))
        .route("/npc/{zone}/{name}", get(creature_in_zone))
        .route("/zone/{name}", get(zone))
        .route("/tradeskill/{name}", get(tradeskill))
        .route("/spells", get(spell_list))
        .route("/spell/{id}", get(spell))
        .route("/reincarnation", get(reincarnation))
        .route("/artes", get(artes))
        .route("/servers", get(server_list))
        // The front page still carries the list at its foot -- "what changed
        // lately" is a front-page question. This is the other one, and it is
        // the address a reader guesses: `patches` sits in EQLDB_SECTIONS
        // beside eleven other sections and was the only one whose name was
        // not also a page.
        .route("/patches", get(patch_list))
        .route("/patch/{date}", get(patch))
        .route("/aa", get(aa_list))
        .route("/aa/{name}", get(aa))
        .route("/quests", get(quest_list))
        .route("/achievements", get(achievement_list))
        .route("/achievement/{name}", get(achievement))
        .route("/factions", get(faction_list))
        .route("/faction/{name}", get(faction))
        .route("/quest/{name}", get(quest))
        .route("/recipe/{id}", get(recipe))
        .route("/embed/spell/{id}", get(embed_spell))
        .route("/api/ability/{name}", get(api_ability))
        .route("/api/ability", get(api_ability_named))
        .route("/api/skill/{name}", get(api_skill))
        .route("/api/spell/{id}", get(api_spell))
        .route("/api/spell", get(api_spell_named))
        .route("/api/census", get(api_census))
        .route("/api/recipes", get(api_recipes))
        .route("/api/guides", get(api_guides))
        .route("/api/guides/{slug}", get(api_guide))
        .route("/api/items/wanted", get(api_items_wanted))
        .route("/api/bundle", axum::routing::post(api_upload_bundle))
        .route("/api/readings", axum::routing::post(api_post_reading))
        .route(
            "/api/readings/icon",
            axum::routing::post(api_post_reading_icon),
        )
        .route("/api/readings/known", get(api_readings_known))
        .route("/api/readings/verdicts", get(api_reading_verdicts))
        .route("/api/shots", axum::routing::post(api_upload_shot))
        .route("/api/shots/zip", axum::routing::post(api_upload_shot_zip))
        .route("/maps", get(map_index))
        .route("/maps/{file}", get(map_svg))
        .route("/api/quest/{name}", get(api_quest))
        .route("/api/item/{id}", get(api_item))
        .route("/api/item", get(api_item_named))
        .route("/api/npc/{id}", get(api_creature))
        .route("/api/npc", get(api_creature_named))
        .route("/api/zone/{name}", get(api_zone))
        .route("/api/card/{kind}/{key}", get(api_card))
        .layer(axum::middleware::from_fn(etagged))
        .layer(axum::middleware::from_fn(no_nul))
        // Outside `etagged`: the theme is part of what the body says, so two
        // palettes of the same page are two bodies and must not share an
        // ETag. Running the scope outermost means the body is already drawn
        // in the right palette by the time the hash is taken.
        .layer(axum::middleware::from_fn(themed))
        .fallback(fallback)
        // After the fallback, so the 404 page is inside it too.
        .layer(axum::middleware::from_fn(csp_on_html))
        .with_state(app)
}
