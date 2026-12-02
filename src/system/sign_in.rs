//! Starting GameFocus with Windows: a Task Scheduler task that starts it at the user's sign-in, hidden to the tray, with
//! the highest rights the account has — so no UAC prompt at every sign-in. GameFocus always has those rights, which
//! making and removing the task needs.

use windows::Win32::Foundation::{VARIANT_FALSE, VARIANT_TRUE};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::TaskScheduler::{
    IExecAction, ILogonTrigger, ITaskDefinition, ITaskFolder, ITaskService, TASK_ACTION_EXEC, TASK_CREATE_OR_UPDATE,
    TASK_INSTANCES_IGNORE_NEW, TASK_LOGON_INTERACTIVE_TOKEN, TASK_RUNLEVEL_HIGHEST, TASK_TRIGGER_LOGON, TaskScheduler,
};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{BSTR, Interface};

use crate::APP_NAME;
use crate::system::com::Com;

/// Command-line option: start with the window hidden to the tray (how the task starts GameFocus).
pub(crate) const TRAY_OPTION: &str = "--tray";

/// Process priority of the task, as Task Scheduler counts it: normal (its default of 7 is below normal).
const TASK_PRIORITY: i32 = 4;

/// A failure to read or change the task.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SignInError {
    /// Task Scheduler refused.
    #[error(transparent)]
    Task(#[from] windows::core::Error),
    /// The exe's own path is unknown.
    #[error(transparent)]
    Exe(#[from] std::io::Error),
}

/// The sign-in task of GameFocus.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SignInTask;

impl SignInTask {
    /// Whether the task exists.
    pub(crate) fn exists() -> bool {
        let _com: Com = Com::init();
        // SAFETY: a method call on a live COM object with a string that lives across the call.
        service()
            .and_then(|service: ITaskService| root_folder(&service))
            .and_then(|folder: ITaskFolder| unsafe { folder.GetTask(&BSTR::from(task_name())) })
            .is_ok()
    }

    /// Makes (`on`) or removes the task.
    ///
    /// # Errors
    ///
    /// Fails when the exe's path is unknown or Task Scheduler refuses.
    pub(crate) fn set(on: bool) -> Result<(), SignInError> {
        let _com: Com = Com::init();
        let service: ITaskService = service()?;
        let folder: ITaskFolder = root_folder(&service)?;
        let name: BSTR = BSTR::from(task_name());
        if !on {
            if !Self::exists() {
                return Ok(());
            }
            // SAFETY: a method call on a live COM object with a string that lives across the call.
            return Ok(unsafe { folder.DeleteTask(&name, 0) }?);
        }
        let program: std::path::PathBuf = std::env::current_exe()?;
        let account: BSTR = BSTR::from(account());
        // SAFETY: method calls on live COM objects with strings that live across each call; the interfaces asked for by
        // `cast` are those of the trigger and the action just made with those types.
        unsafe {
            let task: ITaskDefinition = service.NewTask(0)?;
            let registration = task.RegistrationInfo()?;
            registration.SetAuthor(&BSTR::from(APP_NAME))?;
            registration
                .SetDescription(&BSTR::from(format!("Starts {APP_NAME} at sign-in, with administrator rights.")))?;
            let principal = task.Principal()?;
            principal.SetUserId(&account)?;
            principal.SetLogonType(TASK_LOGON_INTERACTIVE_TOKEN)?;
            principal.SetRunLevel(TASK_RUNLEVEL_HIGHEST)?;
            // A task's defaults would skip it on battery and stop it after three days.
            let settings = task.Settings()?;
            settings.SetDisallowStartIfOnBatteries(VARIANT_FALSE)?;
            settings.SetStopIfGoingOnBatteries(VARIANT_FALSE)?;
            settings.SetExecutionTimeLimit(&BSTR::from("PT0S"))?;
            settings.SetPriority(TASK_PRIORITY)?;
            settings.SetMultipleInstances(TASK_INSTANCES_IGNORE_NEW)?;
            settings.SetAllowDemandStart(VARIANT_TRUE)?;
            let trigger: ILogonTrigger = task.Triggers()?.Create(TASK_TRIGGER_LOGON)?.cast()?;
            trigger.SetUserId(&account)?;
            let action: IExecAction = task.Actions()?.Create(TASK_ACTION_EXEC)?.cast()?;
            action.SetPath(&BSTR::from(program.display().to_string()))?;
            action.SetArguments(&BSTR::from(TRAY_OPTION))?;
            folder.RegisterTaskDefinition(
                &name,
                &task,
                TASK_CREATE_OR_UPDATE.0,
                &VARIANT::default(),
                &VARIANT::default(),
                TASK_LOGON_INTERACTIVE_TOKEN,
                &VARIANT::default(),
            )?;
        }
        Ok(())
    }
}

/// A connection to this computer's Task Scheduler. COM must be initialized.
fn service() -> windows::core::Result<ITaskService> {
    // SAFETY: COM is initialized for this thread by the callers' `Com`; the method call is on a live COM object, with
    // values that live across it.
    unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        service.Connect(&VARIANT::default(), &VARIANT::default(), &VARIANT::default(), &VARIANT::default())?;
        Ok(service)
    }
}

/// Task Scheduler's root folder, where the task lives.
fn root_folder(service: &ITaskService) -> windows::core::Result<ITaskFolder> {
    // SAFETY: a method call on a live COM object with a string that lives across the call.
    unsafe { service.GetFolder(&BSTR::from(r"\")) }
}

/// Name of the task: one per Windows user.
fn task_name() -> String {
    format!("{APP_NAME} ({})", std::env::var("USERNAME").unwrap_or_default())
}

/// The Windows account of this process, as `DOMAIN\user`.
fn account() -> String {
    let variable = |name: &str| -> String { std::env::var(name).unwrap_or_default() };
    format!(r"{}\{}", variable("USERDOMAIN"), variable("USERNAME"))
}
