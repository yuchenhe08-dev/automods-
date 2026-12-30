use mod_api::{self, ClientHost, ClientTickPreEvent, Hooks};

#[derive(Default)]
struct AutoTool;

#[mod_api::horizon_mod]
impl Hooks for AutoTool {
    fn client_tick_pre(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPreEvent<'_>) {
        let Some(mining) = host.mining_target() else { return; };
        let block_state = host.block_state(mining.pos);
        if block_state.is_air() { return; }

        let current_slot = host.player_selected_slot();
        let inventory = host.player_inventory();
        let mut best_slot: Option<usize> = None;
        let mut best_speed = 1.0_f32;

        for slot in 0..9 {
            let stack = inventory.slot(slot);
            if stack.is_empty() { continue; }
            let speed = host.mining_speed(&stack, &block_state);
            if speed > best_speed {
                best_speed = speed;
                best_slot = Some(slot);
            }
        }

        if let Some(slot) = best_slot {
            if slot != current_slot {
                host.select_hotbar_slot(slot);
            }
        }
    }
}