#[cfg(not(target_arch = "wasm32"))]
mod book_export;
#[cfg(not(target_arch = "wasm32"))]
mod book_safety;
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
mod export_page_input;
mod find_codes;
mod find_footnotes;
mod find_objects;
mod find_scope;
mod frame_columns;
mod hyperlink_cell_text;
mod image_color_settings;
mod insert_break;
mod insert_pages_bounds;
mod insert_pages_parent;
mod jump_line;
#[cfg(not(target_arch = "wasm32"))]
mod layer_delete_unused;
#[cfg(not(target_arch = "wasm32"))]
mod layer_merge_descendants;
mod list_deletes;
mod loaded_text;
#[cfg(not(target_arch = "wasm32"))]
mod output_settings;
mod para_grid;
mod para_rules;
mod para_tabs;
mod param_keys;
mod paste_levels;
mod path_slide;
mod path_type;
mod pdf_backend;
#[cfg(not(target_arch = "wasm32"))]
mod pdf_flatten_print_regressions;
mod preflight_resolution;
mod presets;
mod primary_frame_columns;
mod primary_parent_frames;
mod reflow_rules;
mod removed_words;
#[cfg(not(target_arch = "wasm32"))]
mod save_readability;
#[cfg(not(target_arch = "wasm32"))]
mod save_state_atomicity;
#[cfg(not(target_arch = "wasm32"))]
mod scripting_guide;
mod smart_text_reflow_settings;
mod story_counts;
mod story_frames;
mod story_marks;
mod stroke_tint_range;
mod structure;
mod style_delete;
mod style_groups;
mod style_load_save;
mod table_layout;
mod table_rows_columns;
mod table_style_apply;
mod table_style_clear;
mod table_style_levels;
mod table_style_load;
mod table_styles;
mod text_decorations;
mod text_flow;
mod text_frame_options_enabled;
mod text_insert_memory;
mod text_move_markers;
mod text_thread_regressions;
mod thread_color_safety;
mod type_tool_frames;

#[cfg(not(target_arch = "wasm32"))]
mod save_conflict;
