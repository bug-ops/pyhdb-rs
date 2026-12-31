//! Promises settled from the shared runtime.

use std::future::Future;

use hdbconnect_session::HanaError;
use hdbconnect_session::runtime::{contain, spawn};
use napi::bindgen_prelude::{Env, Object, ToNapiValue};

use crate::error::js_error;

type Resolver<T> = Box<dyn FnOnce(Env) -> napi::Result<T> + Send>;

/// A promise of what `task` returns. A panic of the driver rejects it.
pub fn settle<T, F>(env: &Env, task: F) -> napi::Result<Object<'_>>
where
    T: ToNapiValue + Send + 'static,
    F: Future<Output = Result<T, HanaError>> + Send + 'static,
{
    let (deferred, promise) = env.create_deferred::<T, Resolver<T>>()?;
    spawn(async move {
        let outcome = contain(task).await.and_then(|outcome| outcome);
        deferred.resolve(Box::new(move |env| {
            outcome.map_err(|error| js_error(env, error))
        }));
    });
    Ok(promise)
}
