mod apply_paint;
#[cfg(not(target_arch = "wasm32"))]
mod book_export;
mod book_package;
#[cfg(not(target_arch = "wasm32"))]
mod book_preflight;
#[cfg(not(target_arch = "wasm32"))]
mod book_safety;
mod booklet;
#[cfg(target_arch = "wasm32")]
mod browser_print;
mod button_commands;
mod button_preview;
mod caret_line_end;
mod character_style_from_selection;
mod close_retention;
#[cfg(not(target_arch = "wasm32"))]
mod collection_state_atomicity;
#[cfg(not(target_arch = "wasm32"))]
mod color_policies;
#[cfg(not(target_arch = "wasm32"))]
mod color_profiles;
mod combined_close_glyph;
#[cfg(not(target_arch = "wasm32"))]
mod compose_using;
#[cfg(not(target_arch = "wasm32"))]
mod distribute_locks;
#[cfg(not(target_arch = "wasm32"))]
mod export_check;
mod export_page_input;
#[cfg(not(target_arch = "wasm32"))]
mod export_pdf_options;
mod find_codes;
#[cfg(not(target_arch = "wasm32"))]
mod find_color;
mod find_footnotes;
mod find_objects;
mod find_scope;
#[cfg(not(target_arch = "wasm32"))]
mod flatten_model;
mod flattener_presets;
mod flattener_spreads;
mod gradient_drags;
mod gradient_swatches;
mod hyperlink_cell_text;
mod image_color_settings;
mod insert_pages_bounds;
mod insert_pages_parent;
#[cfg(not(target_arch = "wasm32"))]
mod job_inks;
#[cfg(not(target_arch = "wasm32"))]
mod layer_delete_unused;
#[cfg(not(target_arch = "wasm32"))]
mod layer_merge_descendants;
mod list_deletes;
#[cfg(not(target_arch = "wasm32"))]
mod mixed_inks;
#[cfg(not(target_arch = "wasm32"))]
mod option_names;
mod output_settings;
mod overprint;
mod package;
mod paint_target;
mod para_rules;
mod param_keys;
mod paste_levels;
mod pdf_backend;
#[cfg(not(target_arch = "wasm32"))]
mod pdf_flatten_print_regressions;
#[cfg(not(target_arch = "wasm32"))]
mod pdf_flattening;
mod pdf_presets;
#[cfg(not(target_arch = "wasm32"))]
mod placed_spots;
mod preflight_panel;
mod preflight_profiles;
mod preflight_resolution;
mod presets;
mod primary_frame_columns;
mod print_summary;
mod removed_words;
#[cfg(not(target_arch = "wasm32"))]
mod save_readability;
#[cfg(not(target_arch = "wasm32"))]
mod save_state_atomicity;
#[cfg(not(target_arch = "wasm32"))]
mod scripting_guide;
mod separation_check;
mod separation_marks;
#[cfg(not(target_arch = "wasm32"))]
mod simulate_overprint;
#[cfg(not(target_arch = "wasm32"))]
mod spot_transparency;
#[cfg(not(target_arch = "wasm32"))]
mod stored_lab;
mod story_marks;
mod stroke_tint_range;
mod structure;
mod style_delete;
mod style_groups;
mod style_load_save;
#[cfg(not(target_arch = "wasm32"))]
mod swatch_files;
mod swatch_list;
mod swatch_tints;
mod table_layout;
mod table_rows_columns;
mod table_style_apply;
mod table_style_clear;
mod table_style_levels;
mod table_style_load;
mod table_styles;
mod text_decorations;
mod text_frame_options_enabled;
mod text_gradients;
mod text_insert_memory;
mod text_move_markers;
mod text_thread_regressions;
mod thread_color_safety;
mod trapping;
mod trapping_assign;
mod trapping_check;

#[cfg(not(target_arch = "wasm32"))]
mod save_conflict;
