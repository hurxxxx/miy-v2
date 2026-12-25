//! Stable SQL advisory keys shared by HTTP handlers and long-running workers.
//! Duplicate enum discriminants are a compile error. Keep the worker IDs stable
//! across restarts so an old process still excludes its successor.
#[repr(i64)]
pub(crate) enum Lock {
    Worker = 73490123,
    Build = 73490125,
    AuthLimits = 73490126,
    DeviceAdmission = 73490127,
    Sso = 73490128,
    Account = 73490130,
    Hierarchy = 73490140,
    Signup = 76432935,
    Support = 73310424,
}
