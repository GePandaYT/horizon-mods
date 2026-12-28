fn materialien(
    registry: &horizon_world::registry::BlockRegistry,
    ids: &BlockIds,
) -> ::core::ops::ControlFlow<Vec<i32>> {
    use horizon_world::{
        fluid::{FluidKind, FluidState},
        registry::BlockStateId,
    };
    // Dieselbe Rechnung wie im Spiel, nur auf mehrere Kerne verteilt: das Spiel braucht dafür bei
    // jedem Beitreten fast eine Sekunde, in der kein Bild kommt.
    let material = |state: &horizon_world::chunk::BlockState| {
        ids.id(&state.name, |k| state.properties.get(k).map(String::as_str))
            .unwrap_or(-1)
    };
    let eins = |i: usize| -> [i32; 2] {
        let Some(state) = registry.state(BlockStateId(i as u32)) else {
            return [-1, -1];
        };
        let fluid = FluidState::from_block(state).unwrap_or(FluidState::EMPTY);
        let name = match fluid.kind() {
            FluidKind::Water | FluidKind::FlowingWater => "minecraft:water",
            FluidKind::Lava | FluidKind::FlowingLava => "minecraft:lava",
            FluidKind::Empty => return [material(state), -1],
            FluidKind::Mod(_) | FluidKind::ModFlowing(_) => {
                return [material(state), material(state)];
            }
        };
        let fluid = if state.name == name {
            Some(state)
        } else {
            registry
                .default_state(name)
                .and_then(|id| registry.state(id))
        };
        [material(state), fluid.map_or(-1, material)]
    };
    let zahl = registry.len();
    let kerne = ::std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 16);
    let stueck = zahl.div_ceil(kerne).max(1);
    let mut alle = vec![-1i32; zahl * 2];
    ::std::thread::scope(|s| {
        for (nr, ziel) in alle.chunks_mut(stueck * 2).enumerate() {
            let eins = &eins;
            s.spawn(move || {
                for (i, z) in ziel.chunks_mut(2).enumerate() {
                    z.copy_from_slice(&eins(nr * stueck + i));
                }
            });
        }
    });
    ::core::ops::ControlFlow::Break(alle)
}
