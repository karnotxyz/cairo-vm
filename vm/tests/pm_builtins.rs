use cairo_vm::{
    types::relocatable::{MaybeRelocatable, Relocatable},
    vm::{
        runners::builtin_runner::{HashBuiltinRunner, PoseidonBuiltinRunner},
        vm_memory::memory_segments::MemorySegmentManager,
    },
    Felt252,
};
use starknet_types_core::hash::{Pedersen, Poseidon, StarkHash};

#[test]
fn different_vms_and_operand_order_match_reference_hashes() {
    for x in [0, 1, 2, 3, 0, 2, 3, 1] {
        let mut segments = MemorySegmentManager::new();
        let mut ped = HashBuiltinRunner::new(None, true);
        let mut pos = PoseidonBuiltinRunner::new(None, true);
        ped.initialize_segments(&mut segments);
        pos.initialize_segments(&mut segments);
        let a = Felt252::from(x);
        let b = Felt252::from(3 - x);
        let c = if x == 0 {
            Felt252::MAX
        } else {
            Felt252::from(x * 5)
        };
        let mut input = [a, b, c];
        for (seg, n) in [(0, 2), (1, 3)] {
            for (offset, value) in input.iter().take(n).enumerate() {
                segments
                    .memory
                    .insert_value(Relocatable::from((seg, offset)), *value)
                    .unwrap();
            }
        }
        let expected = Pedersen::hash(&a, &b);
        assert_eq!(
            ped.deduce_memory_cell((0, 2).into(), &segments.memory)
                .unwrap(),
            Some(MaybeRelocatable::from(expected))
        );
        Poseidon::hades_permutation(&mut input);
        for (i, value) in input.iter().enumerate() {
            assert_eq!(
                pos.deduce_memory_cell((1, i + 3).into(), &segments.memory)
                    .unwrap(),
                Some(MaybeRelocatable::from(*value))
            );
        }
    }
}
