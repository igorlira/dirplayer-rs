use async_recursion::async_recursion;

use crate::{
    director::{
        chunks::handler::HandlerDef,
        lingo::{constants::get_opcode_name, opcode::OpCode},
    },
    player::{
        HandlerExecutionResult, PLAYER_OPT, ScriptError, bytecode::{
            arithmetics::ArithmeticsBytecodeHandler, flow_control::FlowControlBytecodeHandler,
            stack::StackBytecodeHandler,
        }, reserve_player_mut, scope::ScopeRef, script::Script, symbols::symbol::Symbol, trace_output
    },
};

use super::{
    compare::CompareBytecodeHandler, get_set::GetSetBytecodeHandler, string::StringBytecodeHandler,
    sprite_compare::SpriteCompareBytecodeHandler, expression_tracker::StackExpressionTracker,
};

thread_local! {
    pub static EXPRESSION_TRACKER: std::cell::RefCell<StackExpressionTracker> =
        std::cell::RefCell::new(StackExpressionTracker::new());
}

/// Lightweight execution history entry - stores only minimal data
/// Strings are generated lazily only when dumping on error
#[derive(Clone, Copy)]
struct ExecutionHistoryEntry {
    opcode: u16,
    bytecode_pos: u32,
    operand: i32,
    handler_name_id: u32,
    script_cast_lib: u32,
    script_cast_member: i32,
}

/// Ring buffer for execution history with minimal memory footprint
const EXECUTION_HISTORY_SIZE: usize = 100;

thread_local! {
    // UnsafeCell, not RefCell: this is written on EVERY bytecode op (~1M/frame),
    // so the RefCell borrow-flag check was pure per-op overhead. wasm is single-
    // threaded and `push`/reads never re-enter, so direct access is sound.
    static EXECUTION_HISTORY: std::cell::UnsafeCell<ExecutionHistory> =
        std::cell::UnsafeCell::new(ExecutionHistory::new());
}

struct ExecutionHistory {
    entries: [ExecutionHistoryEntry; EXECUTION_HISTORY_SIZE],
    write_index: usize,
    count: usize,
}

impl ExecutionHistory {
    const fn new() -> Self {
        Self {
            entries: [ExecutionHistoryEntry {
                opcode: 0,
                bytecode_pos: 0,
                operand: 0,
                handler_name_id: 0,
                script_cast_lib: 0,
                script_cast_member: 0,
            }; EXECUTION_HISTORY_SIZE],
            write_index: 0,
            count: 0,
        }
    }

    #[inline(always)]
    fn push(&mut self, entry: ExecutionHistoryEntry) {
        self.entries[self.write_index] = entry;
        self.write_index = (self.write_index + 1) % EXECUTION_HISTORY_SIZE;
        if self.count < EXECUTION_HISTORY_SIZE {
            self.count += 1;
        }
    }

    fn iter_recent(&self) -> impl Iterator<Item = &ExecutionHistoryEntry> {
        let start = if self.count < EXECUTION_HISTORY_SIZE {
            0
        } else {
            self.write_index
        };

        (0..self.count).map(move |i| {
            let idx = (start + i) % EXECUTION_HISTORY_SIZE;
            &self.entries[idx]
        })
    }
}

/// Records a bytecode execution to the history (lightweight - no string allocation)
#[inline(always)]
fn record_execution(
    opcode_u16: u16,
    bytecode_pos: u32,
    operand: i32,
    handler_name_id: u32,
    script_cast_lib: u32,
    script_cast_member: i32,
) {
    EXECUTION_HISTORY.with(|history| {
        // SAFETY: single-threaded wasm; push does not re-enter or alias.
        unsafe { (*history.get()).push(ExecutionHistoryEntry {
            opcode: opcode_u16,
            bytecode_pos,
            operand,
            handler_name_id,
            script_cast_lib,
            script_cast_member,
        }); }
    });
}

/// Dumps the execution history when an error occurs
/// This is the only place where strings are generated - on demand
pub fn dump_execution_history_on_error(error_message: &str) {
    #[cfg(target_arch = "wasm32")]
    {
        use web_sys::console;

        console::group_collapsed_1(&format!("📜 Bytecode execution history (last {} ops before error)", EXECUTION_HISTORY_SIZE).into());
        console::error_1(&format!("Error: {}", error_message).into());

        EXECUTION_HISTORY.with(|history| {
            // SAFETY: single-threaded; no concurrent writer during error dump.
            let history = unsafe { &*history.get() };
            let player = unsafe { PLAYER_OPT.as_ref() };

            for (i, entry) in history.iter_recent().enumerate() {
                // Convert opcode back to name using num_traits
                let opcode: OpCode = num::FromPrimitive::from_u16(entry.opcode).unwrap_or(OpCode::Invalid);
                let op_name = get_opcode_name(opcode);

                // Try to get handler name from lctx if player is available
                let handler_name = if let Some(player) = player {
                    player.movie.cast_manager
                        .get_cast(entry.script_cast_lib)
                        .ok()
                        .and_then(|cast| cast.lctx.as_ref())
                        .and_then(|lctx| lctx.names.get(entry.handler_name_id as usize))
                        .map(|s| s.as_str())
                        .unwrap_or("?")
                } else {
                    "?"
                };

                let msg = format!(
                    "{:3}. [{:4}] {:20} {:6} ({}@{}:{})",
                    i + 1,
                    entry.bytecode_pos,
                    op_name,
                    entry.operand,
                    handler_name,
                    entry.script_cast_lib,
                    entry.script_cast_member
                );
                console::log_1(&msg.into());
            }
        });

        console::group_end();
    }
}

// trace_output is imported from crate::player

#[derive(Clone)]
pub struct BytecodeHandlerContext {
    pub scope_ref: ScopeRef,
    pub handler_def_ptr: *const HandlerDef,
    pub script_ptr: *const Script,
    pub names_ptr: *const Vec<Symbol>,
    /// Variable-index multiplier for this script (constant for the whole
    /// handler). Cached here so per-opcode variable handlers (getlocal/
    /// setlocal/getparam/getglobal/pushcons/...) don't re-derive it via a
    /// cast lookup on every op — that was pure per-op overhead in tight loops.
    pub multiplier: u32,
}

impl BytecodeHandlerContext {
    /// Get a name from the name table by ID without borrowing player.
    #[inline(always)]
    pub fn get_name(&self, name_id: u16) -> Symbol {
        unsafe {
            let names = &*self.names_ptr;
            names[name_id as usize]
        }
    }
}
pub struct StaticBytecodeHandlerManager {}
impl StaticBytecodeHandlerManager {
    #[inline(always)]
    pub fn call_sync_handler(
        opcode: OpCode,
        ctx: &BytecodeHandlerContext,
    ) -> Result<HandlerExecutionResult, ScriptError> {
        match opcode {
            OpCode::Add => ArithmeticsBytecodeHandler::add(ctx),
            OpCode::PushInt8 => StackBytecodeHandler::push_int(ctx),
            OpCode::PushInt16 => StackBytecodeHandler::push_int(ctx),
            OpCode::PushInt32 => StackBytecodeHandler::push_int(ctx),
            OpCode::PushArgList => StackBytecodeHandler::push_arglist(ctx),
            OpCode::PushArgListNoRet => StackBytecodeHandler::push_arglist_no_ret(ctx),
            OpCode::PushSymb => StackBytecodeHandler::push_symb(ctx),
            OpCode::Swap => StackBytecodeHandler::swap(ctx),
            OpCode::PushVarRef => StackBytecodeHandler::push_var_ref(ctx),
            OpCode::GetProp => GetSetBytecodeHandler::get_prop(ctx),
            OpCode::GetObjProp => GetSetBytecodeHandler::get_obj_prop(ctx),
            OpCode::GetMovieProp => GetSetBytecodeHandler::get_movie_prop(ctx),
            OpCode::Set => GetSetBytecodeHandler::set(ctx),
            OpCode::Ret => FlowControlBytecodeHandler::ret(ctx),
            OpCode::JmpIfZ => FlowControlBytecodeHandler::jmp_if_zero(ctx),
            OpCode::Jmp => FlowControlBytecodeHandler::jmp(ctx),
            // GetGlobal2 (0x48) / SetGlobal2 (0x4e) are alternate encodings of
            // GetGlobal/SetGlobal emitted by older (D4) compilers; same
            // semantics. hackey initMain uses setGlobal2.
            OpCode::GetGlobal | OpCode::GetGlobal2 => GetSetBytecodeHandler::get_global(ctx),
            OpCode::SetGlobal | OpCode::SetGlobal2 => GetSetBytecodeHandler::set_global(ctx),
            OpCode::PushCons => StackBytecodeHandler::push_cons(ctx),
            OpCode::PushZero => StackBytecodeHandler::push_zero(ctx),
            OpCode::GetField => GetSetBytecodeHandler::get_field(ctx),
            OpCode::GetLocal => GetSetBytecodeHandler::get_local(ctx),
            OpCode::SetLocal => GetSetBytecodeHandler::set_local(ctx),
            OpCode::GetParam => GetSetBytecodeHandler::get_param(ctx),
            OpCode::SetMovieProp => GetSetBytecodeHandler::set_movie_prop(ctx),
            OpCode::PushPropList => StackBytecodeHandler::push_prop_list(ctx),
            OpCode::Gt => CompareBytecodeHandler::gt(ctx),
            OpCode::Lt => CompareBytecodeHandler::lt(ctx),
            OpCode::GtEq => CompareBytecodeHandler::gt_eq(ctx),
            OpCode::LtEq => CompareBytecodeHandler::lt_eq(ctx),
            OpCode::Sub => ArithmeticsBytecodeHandler::sub(ctx),
            OpCode::EndRepeat => FlowControlBytecodeHandler::end_repeat(ctx),
            OpCode::SetProp => GetSetBytecodeHandler::set_prop(ctx),
            OpCode::PushList => StackBytecodeHandler::push_list(ctx),
            OpCode::Not => CompareBytecodeHandler::not(ctx),
            OpCode::NtEq => CompareBytecodeHandler::nt_eq(ctx),
            OpCode::TheBuiltin => GetSetBytecodeHandler::the_built_in(ctx),
            OpCode::Peek => StackBytecodeHandler::peek(ctx),
            OpCode::Pop => StackBytecodeHandler::pop(ctx),
            OpCode::And => CompareBytecodeHandler::and(ctx),
            OpCode::Eq => CompareBytecodeHandler::eq(ctx),
            OpCode::SetParam => GetSetBytecodeHandler::set_param(ctx),
            OpCode::GetChainedProp => GetSetBytecodeHandler::get_chained_prop(ctx),
            OpCode::ContainsStr => StringBytecodeHandler::contains_str(ctx),
            OpCode::Contains0Str => StringBytecodeHandler::contains_0str(ctx),
            OpCode::JoinPadStr => StringBytecodeHandler::join_pad_str(ctx),
            OpCode::JoinStr => StringBytecodeHandler::join_str(ctx),
            OpCode::Get => GetSetBytecodeHandler::get(ctx),
            OpCode::Mod => ArithmeticsBytecodeHandler::mod_handler(ctx),
            OpCode::GetChunk => StringBytecodeHandler::get_chunk(ctx),
            OpCode::Put => StringBytecodeHandler::put(ctx),
            OpCode::Or => CompareBytecodeHandler::or(ctx),
            OpCode::Inv => ArithmeticsBytecodeHandler::inv(ctx),
            OpCode::Div => ArithmeticsBytecodeHandler::div(ctx),
            OpCode::PushFloat32 => StackBytecodeHandler::push_f32(ctx),
            OpCode::Mul => ArithmeticsBytecodeHandler::mul(ctx),
            OpCode::PushChunkVarRef => StackBytecodeHandler::push_chunk_var_ref(ctx),
            OpCode::PushVarRef => StackBytecodeHandler::push_var_ref(ctx),
            OpCode::DeleteChunk => StringBytecodeHandler::delete_chunk(ctx),
            OpCode::GetTopLevelProp => GetSetBytecodeHandler::get_top_level_prop(ctx),
            OpCode::PutChunk => StringBytecodeHandler::put_chunk(ctx),
            OpCode::OntoSpr => SpriteCompareBytecodeHandler::onto_sprite(ctx),
            OpCode::IntoSpr => SpriteCompareBytecodeHandler::into_sprite(ctx),
            OpCode::CallJavaScript => FlowControlBytecodeHandler::call_javascript(ctx),
            OpCode::StartTell => FlowControlBytecodeHandler::start_tell(ctx),
            OpCode::EndTell => FlowControlBytecodeHandler::end_tell(ctx),
            _ => {
                let prim = num::ToPrimitive::to_u16(&opcode).unwrap();
                let name = get_opcode_name(opcode);
                let fmt = format!("No handler for opcode {name} ({prim:#04x})");
                Err(ScriptError::new(fmt))
            }
        }
    }

    #[inline(always)]
    pub fn has_async_handler(opcode: &OpCode) -> bool {
        match opcode {
            OpCode::NewObj => true,
            OpCode::ExtCall => true,
            OpCode::ObjCall => true,
            OpCode::ObjCallV4 => true,
            OpCode::LocalCall => true,
            OpCode::SetObjProp => true,
            OpCode::GetObjProp | OpCode::GetChainedProp => true,
            OpCode::TellCall => true,
            _ => false,
        }
    }

    #[inline(always)]
    pub async fn call_async_handler(
        opcode: OpCode,
        ctx: &BytecodeHandlerContext,
    ) -> Result<HandlerExecutionResult, ScriptError> {
        match opcode {
            OpCode::NewObj => StackBytecodeHandler::new_obj(&ctx).await,
            OpCode::ExtCall => FlowControlBytecodeHandler::ext_call(&ctx).await,
            OpCode::ObjCall => FlowControlBytecodeHandler::obj_call(&ctx).await,
            OpCode::ObjCallV4 => FlowControlBytecodeHandler::obj_call_v4(&ctx).await,
            OpCode::LocalCall => FlowControlBytecodeHandler::local_call(&ctx).await,
            OpCode::SetObjProp => GetSetBytecodeHandler::set_obj_prop(&ctx).await,
            OpCode::GetObjProp => GetSetBytecodeHandler::get_obj_prop_async(&ctx).await,
            OpCode::GetChainedProp => GetSetBytecodeHandler::get_chained_prop_async(&ctx).await,
            OpCode::TellCall => FlowControlBytecodeHandler::tell_call(&ctx).await,
            _ => {
                let prim = num::ToPrimitive::to_u16(&opcode).unwrap();
                let name = get_opcode_name(opcode);
                let fmt = format!("No handler for opcode {name} ({prim:#04x})");
                Err(ScriptError::new(fmt))
            }
        }
    }
}

/// Synchronous fast path for bytecode dispatch.
///
/// The vast majority of opcodes (pushes, gets/sets, arithmetic, jumps) are
/// synchronous, yet routing every one of them through the `async`
/// `player_execute_bytecode` + `.await` makes each op build and poll a future
/// state machine. That fixed per-op cost dominates the interpreter (the
/// throughput benchmark shows ~78 ns/op with the work itself being a small
/// fraction).
///
/// This reads the current opcode and, when it is NOT one of the handful of
/// genuinely-async opcodes (calls / NewObj / SetObjProp), executes it directly
/// and returns the result — no future, no await. It returns `None` when the
/// opcode needs the async path, so the caller falls back to
/// `player_execute_bytecode(&ctx).await`.
#[inline]
pub fn try_execute_bytecode_sync(
    ctx: &BytecodeHandlerContext,
) -> Option<Result<HandlerExecutionResult, ScriptError>> {
    let opcode = {
        // The ACTIVE player, not PLAYER_OPT. PLAYER_OPT is always the host; a
        // nested #movie runs with ACTIVE_PLAYER_ID != 0, so reading the scope
        // from the host gave a DIFFERENT scope than the one being executed and
        // dispatched whatever opcode sat at the host scope's bytecode_index.
        // Neopets g349 (a #movie inside dgs_loader) died in its own prepareMovie
        // with "jmp_if_zero: stack underflow … bytecode_index=0" — index 0 being
        // the host scope, while the sub was mid-handler with an empty stack.
        let player = unsafe { crate::player::player_ref() };
        let scope = player.scopes.get(ctx.scope_ref).unwrap();
        let handler = unsafe { &*ctx.handler_def_ptr };
        if scope.bytecode_index >= handler.bytecode_array.len() {
            return Some(Ok(HandlerExecutionResult::Stop));
        }
        handler.bytecode_array[scope.bytecode_index].opcode
    };
    try_execute_opcode_sync(opcode, ctx)
}

/// `try_execute_bytecode_sync` for a caller that has ALREADY decoded the
/// opcode. The driver loop reads the scope's `bytecode_index` every op anyway,
/// so having it re-read the scope here duplicated a lookup per opcode.
#[inline(always)]
pub fn try_execute_opcode_sync(
    opcode: OpCode,
    ctx: &BytecodeHandlerContext,
) -> Option<Result<HandlerExecutionResult, ScriptError>> {
    // Keep ordinary property reads on the hot synchronous path. Only an
    // uncached Flash thumbnail has to yield while the browser paints pixels.
    if matches!(opcode, OpCode::GetObjProp | OpCode::GetChainedProp)
        && !GetSetBytecodeHandler::obj_prop_needs_prepare(ctx) {
        return Some(StaticBytecodeHandlerManager::call_sync_handler(opcode, ctx));
    }
    if StaticBytecodeHandlerManager::has_async_handler(&opcode) {
        None
    } else {
        // Per-opcode profiling frame, but only build it when actually recording.
        // `get_opcode_name` is a HashMap lookup, so computing the frame name
        // eagerly would tax every op even in production. Gate on `is_recording`
        // so the non-recording fast path stays a single atomic load.
        let _op_scope = if crate::player::profiling::is_recording() {
            Some(crate::player::profiling::ProfileScope::new(
                crate::director::lingo::constants::get_opcode_name(opcode),
            ))
        } else {
            None
        };
        Some(StaticBytecodeHandlerManager::call_sync_handler(opcode, ctx))
    }
}

#[inline(always)]
pub async fn player_execute_bytecode<'a>(
    ctx: &BytecodeHandlerContext,
) -> Result<HandlerExecutionResult, ScriptError> {
    // let (opcode, bytecode_text, should_trace) = {
    let (opcode, should_trace) = {
        let player = unsafe { crate::player::player_ref() };
        let scope = player.scopes.get(ctx.scope_ref).unwrap();

        let handler = unsafe { &*ctx.handler_def_ptr };
        let script = unsafe { &*ctx.script_ptr };
        if scope.bytecode_index >= handler.bytecode_array.len() {
            return Ok(HandlerExecutionResult::Stop);
        }
        let bytecode = &handler.bytecode_array[scope.bytecode_index];

        // Always record to lightweight execution history (minimal overhead - just copying integers)
        // record_execution(
        //     num::ToPrimitive::to_u16(&bytecode.opcode).unwrap_or(0),
        //     bytecode.pos as u32,
        //     bytecode.obj as i32,
        //     handler.name_id as u32,
        //     script.member_ref.cast_lib as u32,
        //     script.member_ref.cast_member,
        // );

        let should_trace = player.movie.trace_script;
        // let bytecode_text = if should_trace {
        //     let cast = player.movie.cast_manager
        //         .get_cast(script.member_ref.cast_lib as u32)
        //         .unwrap();
        //     let lctx = cast.lctx.as_ref().unwrap();
        //     let multiplier = crate::director::file::get_variable_multiplier(
        //         cast.capital_x,
        //         cast.dir_version
        //     );

        //     // Generate annotation using expression tracker
        //     let annotation = EXPRESSION_TRACKER.with(|tracker| {
        //         let mut tracker = tracker.borrow_mut();
                
        //         // Get literals from script
        //         let script = unsafe { &*ctx.script_ptr };
        //         let literals = &script.chunk.literals;
                
        //         tracker.process_bytecode(bytecode, lctx, handler, multiplier, literals)
        //     });

        //     // Format like LASM
        //     let op_name = crate::director::lingo::constants::get_opcode_name(bytecode.opcode);
        //     let mut text = format!("[{:3}] {}", bytecode.pos, op_name);
            
        //     // Add operand for some opcodes
        //     match bytecode.opcode {
        //         OpCode::SetLocal | OpCode::GetLocal | OpCode::SetParam | OpCode::GetParam => {
        //             // These show the variable name in the opcode part
        //         }
        //         _ if bytecode.obj != 0 => {
        //             text.push_str(&format!(" {}", bytecode.obj));
        //         }
        //         _ => {}
        //     }
            
        //     // Pad with dots
        //     let current_len = text.len();
        //     let target_len = 42;
        //     if current_len < target_len {
        //         text.push(' ');
        //         text.push_str(&".".repeat(target_len - current_len));
        //     }
            
        //     // Add annotation
        //     if !annotation.is_empty() {
        //         text.push(' ');
        //         text.push_str(&annotation);
        //     }
            
        //     text
        // } else {
        //     String::new()
        // };

        // (bytecode.opcode, bytecode_text, should_trace)
        (bytecode.opcode, should_trace)
    };

    // Trace bytecode execution before running
    // if should_trace {
    //     let trace_file = {
    //         let player = unsafe { PLAYER_OPT.as_ref().unwrap() };
    //         let msg = format!("--> {}", bytecode_text);
    //         trace_output(player, &msg);
    //         player.movie.trace_log_file.clone()
    //     };
    // }

    // Execute the bytecode (profiled under the opcode's name, lazily — the
    // name lookup is a HashMap hit, so only pay it while recording).
    let result = {
        let _op_scope = if crate::player::profiling::is_recording() {
            Some(crate::player::profiling::ProfileScope::new(
                crate::director::lingo::constants::get_opcode_name(opcode),
            ))
        } else {
            None
        };
        if StaticBytecodeHandlerManager::has_async_handler(&opcode) {
            StaticBytecodeHandlerManager::call_async_handler(opcode, ctx).await
        } else {
            StaticBytecodeHandlerManager::call_sync_handler(opcode, ctx)
        }
    };

    // Trace assignment results after execution (for specific opcodes)
    // if should_trace && result.is_ok() {
    //     match opcode {
    //         OpCode::SetLocal | OpCode::SetGlobal | OpCode::SetParam => {
    //             reserve_player_mut(|player| {
    //                 let scope = player.scopes.get(ctx.scope_ref).unwrap();
    //                 let handler = unsafe { &*ctx.handler_def_ptr };
    //                 let script = unsafe { &*ctx.script_ptr };
    //                 let bytecode = &handler.bytecode_array[scope.bytecode_index];
                    
    //                 // Get lingo_context and multiplier from the cast
    //                 let cast = player.movie.cast_manager
    //                     .get_cast(script.member_ref.cast_lib as u32)
    //                     .unwrap();
    //                 let lctx = cast.lctx.as_ref().unwrap();
    //                 let multiplier = crate::director::file::get_variable_multiplier(
    //                     cast.capital_x,
    //                     cast.dir_version
    //                 );
                    
    //                 let var_name = match opcode {
    //                     OpCode::SetLocal => {
    //                         let local_index = (bytecode.obj as u32 / multiplier) as usize;
    //                         handler.local_name_ids
    //                             .get(local_index)
    //                             .and_then(|&name_id| lctx.names.get(name_id as usize))
    //                             .map(|s| s.as_str())
    //                             .unwrap_or("UNKNOWN")
    //                             .to_string()
    //                     }
    //                     OpCode::SetGlobal => {
    //                         lctx.names
    //                             .get(bytecode.obj as usize)
    //                             .map(|s| s.as_str())
    //                             .unwrap_or("UNKNOWN")
    //                             .to_string()
    //                     }
    //                     OpCode::SetParam => {
    //                         let param_index = (bytecode.obj as u32 / multiplier) as usize;
    //                         handler.argument_name_ids
    //                             .get(param_index)
    //                             .and_then(|&name_id| lctx.names.get(name_id as usize))
    //                             .map(|s| s.as_str())
    //                             .unwrap_or("UNKNOWN")
    //                             .to_string()
    //                     }
    //                     _ => "UNKNOWN".to_string()
    //                 };
                    
    //                 // Get the value that was just set (should be on top of stack or stored)
    //                 let value_str = if scope.stack.len() > 0 {
    //                     use crate::player::datum_formatting::format_datum;
    //                     let value_ref = &scope.stack[scope.stack.len() - 1];
    //                     format_datum(value_ref, player)
    //                 } else {
    //                     "void".to_string()
    //                 };
                    
    //                 let trace_file = player.movie.trace_log_file.clone();
                    

    //                 let msg = format!("== {} = {}", var_name, value_str);
    //                 trace_output(player, &msg);

    //                 (trace_file, var_name, value_str)
    //             });
    //         }
    //         _ => {}
    //     }
    // }

    result
}
