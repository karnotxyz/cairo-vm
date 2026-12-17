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

#[test]
fn program_initialization_preserves_suffix_access_and_conflicts() {
    use cairo_vm::{
        types::{layout_name::LayoutName, program::Program},
        vm::runners::cairo_runner::CairoRunner,
    };
    let program = Program::new(
        vec![],
        vec![Felt252::ONE.into(), Felt252::TWO.into()],
        Some(0),
        Default::default(),
        Default::default(),
        Default::default(),
        vec![],
        None,
    )
    .unwrap();
    for conflict in [false, true] {
        let mut runner =
            CairoRunner::new(&program, LayoutName::plain, None, false, false, false).unwrap();
        runner.initialize_segments(None);
        let base = runner.vm.get_pc();
        let extra = (base + 2usize).unwrap();
        runner.vm.insert_value(extra, Felt252::from(19)).unwrap();
        if conflict {
            runner.vm.insert_value(base, Felt252::ZERO).unwrap();
        }
        let init = runner.initialize_function_entrypoint(0, vec![], Felt252::ZERO.into());
        assert_eq!(init.is_err(), conflict);
        assert_eq!(
            *runner.vm.get_integer(base).unwrap(),
            if conflict {
                Felt252::ZERO
            } else {
                Felt252::ONE
            }
        );
        assert_eq!(
            *runner.vm.get_integer((base + 1usize).unwrap()).unwrap(),
            Felt252::TWO
        );
        assert_eq!(*runner.vm.get_integer(extra).unwrap(), Felt252::from(19));
        assert_eq!(runner.vm.is_accessed(&base).unwrap(), !conflict);
        assert!(!runner.vm.is_accessed(&extra).unwrap());
    }
}

#[cfg(all(feature = "extensive_hints", not(feature = "test_utils")))]
#[test]
fn compiled_hints_have_run_local_extensions_and_consume_steps() {
    use cairo_vm::{
        hint_processor::hint_processor_definition::{
            CompiledHints, HintExtension, HintProcessorLogic,
        },
        serde::deserialize_program::{FlowTrackingData, HintParams},
        types::{exec_scope::ExecutionScopes, layout_name::LayoutName, program::Program},
        vm::{
            errors::hint_errors::HintError,
            runners::cairo_runner::{CairoRunner, ResourceTracker},
        },
    };
    use std::{any::Any, rc::Rc};
    struct Processor {
        table: CompiledHints,
        seen: Vec<u8>,
        steps: usize,
        extend: bool,
    }
    impl ResourceTracker for Processor {
        fn consume_step(&mut self) {
            self.steps += 1;
        }
        fn consumed(&self) -> bool {
            self.steps == 2
        }
    }
    impl HintProcessorLogic for Processor {
        fn compiled_hints(&self, _: &Program) -> Option<CompiledHints> {
            Some(self.table.clone())
        }
        fn execute_hint(
            &mut self,
            _: &mut VirtualMachine,
            _: &mut ExecutionScopes,
            _: &Box<dyn Any>,
        ) -> Result<(), HintError> {
            panic!("expected extensive hint dispatch")
        }
        fn execute_hint_extensive(
            &mut self,
            _: &mut VirtualMachine,
            _: &mut ExecutionScopes,
            data: &Box<dyn Any>,
        ) -> Result<HintExtension, HintError> {
            let value = *data.downcast_ref::<u8>().unwrap();
            self.seen.push(value);
            let mut additions = HintExtension::new();
            if self.extend && value == 1 {
                additions.insert((0, 0).into(), vec![Box::new(99u8)]);
                additions.insert((0, 2).into(), vec![Box::new(4u8)]);
            }
            if value == 2 {
                additions.insert((0, 2).into(), vec![]);
            }
            Ok(additions)
        }
    }
    let hint = HintParams {
        code: "test".into(),
        accessible_scopes: vec![],
        flow_tracking_data: FlowTrackingData {
            ap_tracking: Default::default(),
            reference_ids: Default::default(),
        },
    };
    let op = Felt252::from(0x480680017fff8000u64);
    let prog = Program::new(
        vec![],
        vec![
            op.into(),
            Felt252::ONE.into(),
            op.into(),
            Felt252::TWO.into(),
        ],
        Some(0),
        [(0, vec![hint.clone(), hint.clone()]), (2, vec![hint])].into(),
        Default::default(),
        Default::default(),
        vec![],
        None,
    )
    .unwrap();
    let table: CompiledHints = Rc::new(vec![Box::new(1u8), Box::new(2u8), Box::new(3u8)]);
    for extend in [true, false] {
        let mut runner =
            CairoRunner::new(&prog, LayoutName::plain, None, false, false, false).unwrap();
        runner.initialize_segments(None);
        runner
            .initialize_function_entrypoint(0, vec![], Felt252::ZERO.into())
            .unwrap();
        runner.vm.set_ap(2);
        runner.vm.set_fp(2);
        let mut processor = Processor {
            table: table.clone(),
            seen: vec![],
            steps: 0,
            extend,
        };
        runner.run_until_pc((0, 4).into(), &mut processor).unwrap();
        assert_eq!(processor.seen, vec![1, 2, if extend { 4 } else { 3 }]);
        assert_eq!(processor.steps, 2);
        assert_eq!(runner.vm.get_current_step(), 2);
    }
}

#[test]
fn sparse_program_stack_writes_require_inputs_and_check_existing_values() {
    let mut vm = VirtualMachine::new(true, false);
    let pc = vm.add_memory_segment();
    let base = vm.add_memory_segment();
    vm.set_fp(2);
    vm.set_ap(2);
    let op = Felt252::from(0x480680017fff8000u64);
    for (i, offset) in [65535usize, 64, 65535, 63 + 128].into_iter().enumerate() {
        let location = (pc + offset).unwrap();
        vm.load_data(location, &[op.into(), Felt252::from(9).into()])
            .unwrap();
        vm.set_pc(location);
        if i == 0 {
            assert!(vm.step_instruction().is_err());
            assert_eq!(vm.get_current_step(), 0);
            vm.insert_value((base + 1usize).unwrap(), Felt252::ZERO)
                .unwrap();
        }
        let dst = vm.get_ap();
        if i == 1 {
            vm.insert_value(dst, Felt252::from(9)).unwrap();
        }
        vm.step_instruction().unwrap();
        assert_eq!(vm.get_current_step(), i + 1);
        assert_eq!(*vm.get_integer(dst).unwrap(), Felt252::from(9));
        assert_eq!(vm.get_pc(), (location + 2usize).unwrap());
        assert_eq!(vm.get_ap(), (dst + 1usize).unwrap());
    }
}

#[test]
fn cairo_one_suffix_reservation_preserves_holes_and_access_flags() {
    let mut vm = VirtualMachine::new(false, false);
    let base = vm.add_memory_segment();
    let cost = vm.add_memory_segment();
    let ret = (base + 65536usize).unwrap();
    let ptr = (ret + 1usize).unwrap();
    vm.insert_value(ret, Felt252::ONE).unwrap();
    assert!(vm.get_maybe(&ptr).is_none());
    vm.insert_value(ptr, cost).unwrap();
    assert!(vm.get_maybe(&base).is_none());
    assert_eq!(vm.get_relocatable(ptr).unwrap(), cost);
    assert!(!vm.is_accessed(&ret).unwrap());
    assert!(vm.insert_value(ret, Felt252::ZERO).is_err());
    assert!(vm
        .insert_value((0isize, usize::MAX).into(), Felt252::ZERO)
        .is_err());
}

#[test]
fn reused_cairo_one_program_is_identity_scoped_and_drops_suffix_and_stack() {
    use cairo_vm::{
        types::{layout_name::LayoutName, program::Program},
        vm::runners::cairo_runner::CairoRunner,
    };
    let make = |v: Felt252| {
        Program::new(
            vec![],
            vec![v.into(); 4096],
            Some(0),
            Default::default(),
            Default::default(),
            Default::default(),
            vec![],
            None,
        )
        .unwrap()
    };
    let a = make(Felt252::ONE);
    let b = make(Felt252::TWO);
    for (i, p) in [&a, &a, &b, &a, &b].into_iter().enumerate() {
        let mut r = CairoRunner::new(p, LayoutName::plain, None, false, false, false).unwrap();
        r.initialize_function_runner_cairo_1(&[]).unwrap();
        let code = (0, 0).into();
        let suffix = (0, 4096).into();
        let slot = (1, 45).into();
        assert!(r.vm.get_maybe(&suffix).is_none());
        assert!(r.vm.get_maybe(&slot).is_none());
        assert_eq!(
            r.vm.get_maybe(&code).is_some(),
            std::env::var("MADARA_PM_VM_REUSE").as_deref() == Ok("1")
        );
        r.vm.insert_value(suffix, Felt252::from(i)).unwrap();
        r.vm.insert_value(slot, Felt252::from(i)).unwrap();
        r.initialize_function_entrypoint(0, vec![], Felt252::ZERO.into())
            .unwrap();
        assert_eq!(
            *r.vm.get_integer(code).unwrap(),
            if std::ptr::eq(p, &a) {
                Felt252::ONE
            } else {
                Felt252::TWO
            }
        );
        assert!(r.vm.is_accessed(&code).unwrap());
        assert!(r.vm.delete_unaccessed(code).is_err());
        assert!(r.vm.insert_value(code, Felt252::ZERO).is_err());
        assert!(r.vm.step_instruction().is_err());
    }
}

#[test]
fn prepared_program_never_reuses_instructions_from_the_suffix() {
    use cairo_vm::{
        types::{layout_name::LayoutName, program::Program},
        vm::runners::cairo_runner::CairoRunner,
    };
    let push = Felt252::from(0x480680017fff8000u64);
    let mut code = vec![Felt252::ZERO.into(); 4097];
    code[0] = push.into();
    code[1] = Felt252::ONE.into();
    let program = Program::new(
        vec![],
        code,
        Some(0),
        Default::default(),
        Default::default(),
        Default::default(),
        vec![],
        None,
    )
    .unwrap();
    for valid in [true, false, true] {
        let mut runner =
            CairoRunner::new(&program, LayoutName::plain, None, false, false, false).unwrap();
        runner.initialize_function_runner_cairo_1(&[]).unwrap();
        runner
            .initialize_function_entrypoint(0, vec![], Felt252::ZERO.into())
            .unwrap();
        runner.initialize_vm().unwrap();
        let vm = &mut runner.vm;
        vm.step_instruction().unwrap();
        let suffix: Relocatable = (0, 4097).into();
        vm.insert_value(suffix, if valid { push } else { Felt252::MAX })
            .unwrap();
        vm.insert_value((suffix + 1usize).unwrap(), Felt252::TWO)
            .unwrap();
        vm.set_pc(suffix);
        assert_eq!(vm.step_instruction().is_ok(), valid);
    }
}

#[test]
fn bulk_load_keeps_reverse_validation_and_partial_writes() {
    use cairo_vm::vm::{errors::memory_errors::MemoryError, vm_memory::memory::ValidationRule};
    let mut vm = VirtualMachine::new(false, false);
    let ptr = vm.add_memory_segment();
    let input = [
        Felt252::ONE.into(),
        Felt252::TWO.into(),
        Felt252::ZERO.into(),
    ];
    let end = vm.load_data(ptr, &input).unwrap();
    assert_eq!(end, (ptr + 3usize).unwrap());
    assert_eq!(vm.load_data(ptr, &input).unwrap(), end);
    assert!(vm.load_data(ptr, &[Felt252::ZERO.into()]).is_err());
    let next = (end + 1usize).unwrap();
    vm.segments.memory.add_validation_rule(
        0,
        ValidationRule(Box::new(move |_, addr| {
            if addr == next {
                Err(MemoryError::UnknownMemoryCell(Box::new(addr)))
            } else {
                Ok(vec![addr])
            }
        })),
    );
    assert!(vm.load_data(end, &input).is_err());
    assert!(vm.get_maybe(&end).is_none());
    assert_eq!(*vm.get_integer(next).unwrap(), Felt252::TWO);
    assert_eq!(
        *vm.get_integer((next + 1usize).unwrap()).unwrap(),
        Felt252::ZERO
    );
}
