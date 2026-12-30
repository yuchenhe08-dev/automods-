use mod_api::{ClientHost, ClientTickPreEvent, Hooks};

#[derive(Default)]
struct AutoTool;

#[mod_api::horizon_mod]
impl Hooks for AutoTool {
    fn client_tick_pre(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPreEvent<'_>) {
        // 1. 仅在玩家正在挖掘方块时触发
        let Some(mining) = host.mining_target() else {
            return;
        };
        let block_state = host.block_state(mining.pos);
        if block_state.is_air() {
            return;
        }

        // 2. 读取当前快捷栏槽位
        let current_slot = host.player_selected_slot();
        let inventory = host.player_inventory();

        // 3. 在快捷栏 0..9 中寻找挖掘速度最快的工具
        let mut best_slot: Option<usize> = None;
        let mut best_speed = 1.0_f32; // 空手基础速度

        for slot in 0..9 {
            let stack = inventory.slot(slot);
            if stack.is_empty() {
                continue;
            }
            let speed = host.mining_speed(&stack, &block_state);
            if speed > best_speed {
                best_speed = speed;
                best_slot = Some(slot);
            }
        }

        // 4. 如果找到更快的工具，切换槽位
        if let Some(slot) = best_slot {
            if slot != current_slot {
                host.select_hotbar_slot(slot);
            }
        }
    }
}