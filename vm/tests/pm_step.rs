use cairo_vm::{types::relocatable::Relocatable, vm::vm_core::VirtualMachine, Felt252};

#[test]
fn stepping_handles_repeated_pc_skip_other_segments_and_errors() {
    let mut vm = VirtualMachine::new(true, false);
    let pc = vm.add_memory_segment();
    let base = vm.add_memory_segment();
    vm.insert_value(base, Felt252::ZERO).unwrap();
    vm.insert_value((base + 1usize).unwrap(), Felt252::ZERO)
        .unwrap();
    vm.set_fp(2);
    vm.set_ap(2);
    let ap = vm.get_ap();
    let other = vm.add_memory_segment();
    // [ap] = 5, ap++.
    let op = Felt252::from(0x480680017fff8000u64);
    vm.load_data(pc, &[op.into(), Felt252::from(5).into()])
        .unwrap();
    vm.load_data(other, &[op.into(), Felt252::from(6).into()])
        .unwrap();
    for (i, location) in [pc, pc, other].into_iter().enumerate() {
        vm.set_pc(location);
        vm.step_instruction().unwrap();
        assert_eq!(vm.get_pc(), (location + 2usize).unwrap());
        assert_eq!(vm.get_ap(), (ap + (i + 1)).unwrap());
        assert_eq!(
            *vm.get_integer((ap + i).unwrap()).unwrap(),
            Felt252::from(if i == 2 { 6 } else { 5 })
        );
    }
    vm.set_pc(pc);
    vm.skip_next_instruction_execution();
    vm.step_instruction().unwrap();
    assert_eq!(vm.get_current_step(), 3);
    assert_eq!(vm.get_pc(), (pc + 2usize).unwrap());
    assert!(vm.step_instruction().is_err());
    vm.set_pc(pc);
    vm.insert_value(vm.get_ap(), Felt252::ONE).unwrap();
    assert!(vm.step_instruction().is_err());
    vm.set_ap(6);
    vm.step_instruction().unwrap();
    assert_eq!(vm.get_current_step(), 4);
    assert_eq!(vm.get_ap(), Relocatable::from((1, 7)));
}

#[test]
fn operand_relocation_is_preserved() {
    let mut vm = VirtualMachine::new(false, false);
    let pc = vm.add_memory_segment();
    let base = vm.add_memory_segment();
    vm.insert_value(base, Felt252::ZERO).unwrap();
    vm.insert_value((base + 1usize).unwrap(), Felt252::ZERO)
        .unwrap();
    vm.set_fp(2);
    vm.set_ap(2);
    let ap = vm.get_ap();
    let temporary = vm.add_temporary_segment();
    let real = vm.add_memory_segment();
    vm.load_data(
        pc,
        &[
            Felt252::from(0x480680017fff8000u64).into(),
            (temporary + 4usize).unwrap().into(),
        ],
    )
    .unwrap();
    vm.add_relocation_rule(temporary, real.into()).unwrap();
    vm.step_instruction().unwrap();
    assert_eq!(vm.get_relocatable(ap).unwrap(), (real + 4usize).unwrap());
}

#[test]
fn contiguous_inserts_still_validate_and_reject_overwrites() {
    use cairo_vm::vm::{errors::memory_errors::MemoryError, vm_memory::memory::ValidationRule};
    let mut vm = VirtualMachine::new(false, false);
    let base = vm.add_memory_segment();
    let second = (base + 1usize).unwrap();
    vm.segments.memory.add_validation_rule(
        0,
        ValidationRule(Box::new(move |_, addr| {
            if addr == second {
                Err(MemoryError::UnknownMemoryCell(Box::new(addr)))
            } else {
                Ok(vec![addr])
            }
        })),
    );
    vm.insert_value(base, Felt252::ONE).unwrap();
    vm.insert_value(base, Felt252::ONE).unwrap();
    assert!(matches!(
        vm.insert_value(base, Felt252::ZERO),
        Err(MemoryError::InconsistentMemory(_))
    ));
    assert!(matches!(
        vm.insert_value(second, Felt252::ONE),
        Err(MemoryError::UnknownMemoryCell(_))
    ));
    assert_eq!(*vm.get_integer(base).unwrap(), Felt252::ONE);
    let tmp = vm.add_temporary_segment();
    vm.insert_value(tmp, base).unwrap();
    assert_eq!(vm.get_relocatable(tmp).unwrap(), base);
}
