use pyo3::{exceptions::PyValueError, prelude::*, types::PyBytes};
use wuhan_mahjong::training as core;
fn error(e: serde_json::Value) -> PyErr {
    PyValueError::new_err(e.to_string())
}
#[pyfunction]
fn opening_lai(wall: u64, seat: usize) -> PyResult<usize> {
    core::opening_lai(wall, seat).map_err(error)
}
#[pyfunction]
#[pyo3(signature=(start,n,workers,minimum=3))]
fn rare_roots(
    py: Python<'_>,
    start: u64,
    n: usize,
    workers: usize,
    minimum: usize,
) -> PyResult<Vec<(u64, usize)>> {
    py.detach(|| core::rare_roots(start, n, workers, minimum))
        .map_err(error)
}
#[pyfunction]
fn collect(
    py: Python<'_>,
    start: u64,
    count: usize,
    bot_seed: u64,
    workers: usize,
) -> PyResult<(Bound<'_, PyBytes>, Vec<usize>)> {
    let (buf, counts) = py
        .detach(|| core::collect(start, count, bot_seed, workers))
        .map_err(error)?;
    Ok((PyBytes::new(py, &buf), counts))
}
#[pyfunction]
fn replay_small(py: Python<'_>, row: &str, bot: u64) -> PyResult<String> {
    let p = serde_json::from_str(row).map_err(|e| PyValueError::new_err(e.to_string()))?;
    py.detach(|| core::replay_small(&p, bot).map(|v| v.to_string()))
        .map_err(error)
}
#[pyfunction]
fn replay_lai(py: Python<'_>, row: &str, bot: u64) -> PyResult<String> {
    let p = serde_json::from_str(row).map_err(|e| PyValueError::new_err(e.to_string()))?;
    py.detach(|| core::replay_lai(&p, bot).map(|v| v.to_string()))
        .map_err(error)
}
#[pyfunction]
fn diagnose(py: Python<'_>, params: &str) -> PyResult<String> {
    let p = serde_json::from_str(params).map_err(|e| PyValueError::new_err(e.to_string()))?;
    py.detach(|| core::diagnose(&p).map(|v| v.to_string()))
        .map_err(error)
}
#[pymodule]
fn mahjong_native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Batch>()?;
    m.add_function(wrap_pyfunction!(opening_lai, m)?)?;
    m.add_function(wrap_pyfunction!(rare_roots, m)?)?;
    m.add_function(wrap_pyfunction!(arena, m)?)?;
    m.add(
        "LAYOUT",
        (
            core::SCHEMA,
            core::STATE,
            core::MAX_ACTIONS,
            core::ACTION,
            core::INPUT,
            core::ROW,
        ),
    )?;
    m.add_function(wrap_pyfunction!(collect, m)?)?;
    m.add_function(wrap_pyfunction!(diagnose, m)?)?;
    m.add_function(wrap_pyfunction!(replay_small, m)?)?;
    m.add_function(wrap_pyfunction!(replay_lai, m)?)?;
    Ok(())
}

#[pyclass]
struct Batch(core::Batch);

type Frame<'py> = (
    Bound<'py, PyBytes>,
    Vec<(usize, usize, usize)>,
    Vec<Option<[i64; 4]>>,
);
#[pymethods]
impl Batch {
    #[staticmethod]
    fn focal(py: Python<'_>, walls: Vec<(u64, usize)>, workers: usize, bot: u64) -> PyResult<Self> {
        py.detach(|| core::Batch::focal(&walls, workers, bot))
            .map(Self)
            .map_err(error)
    }
    fn repeat_lai(
        &mut self,
        index: usize,
        keep: usize,
        gang: usize,
        seed: u64,
        reps: usize,
    ) -> PyResult<(usize, u64, Vec<i64>)> {
        self.0
            .repeat_lai(index, keep, gang, seed, reps)
            .map_err(error)
    }
    fn repeat_pair(
        &mut self,
        index: usize,
        a: usize,
        b: usize,
        seed: u64,
        reps: usize,
    ) -> PyResult<(usize, u64)> {
        self.0.repeat_pair(index, a, b, seed, reps).map_err(error)
    }
    fn general_hu(&self, index: usize) -> PyResult<Option<(usize, Vec<i64>, bool)>> {
        self.0.general_hu(index).map_err(error)
    }
    fn focal_hu(&self, index: usize, seat: usize) -> PyResult<Option<(usize, Vec<i64>, bool)>> {
        self.0.focal_hu(index, seat).map_err(error)
    }
    fn remember(&mut self, index: usize, seat: usize) -> PyResult<(usize, u64)> {
        self.0.remember(index, seat).map_err(error)
    }
    fn recall(&self, py: Python<'_>, ids: Vec<usize>, seed: u64, reps: usize) -> PyResult<Self> {
        py.detach(|| self.0.recall(&ids, seed, reps))
            .map(Self)
            .map_err(error)
    }
    #[new]
    #[pyo3(signature=(start, count, workers, aux, roles=None, bot=0))]
    fn new(
        py: Python<'_>,
        start: u64,
        count: usize,
        workers: usize,
        aux: bool,
        roles: Option<Vec<[u8; 4]>>,
        bot: u64,
    ) -> PyResult<Self> {
        py.detach(|| {
            core::Batch::mixed(
                start,
                count,
                workers,
                aux,
                roles.as_deref().map(|r| (r, bot)),
            )
        })
        .map(Self)
        .map_err(error)
    }
    fn robot_counts(&self) -> Vec<[usize; 4]> {
        self.0.robot_counts()
    }
    fn lai_option(&self, index: usize, keep: usize, gang: usize) -> PyResult<(u64, Vec<i64>)> {
        self.0.lai_option(index, keep, gang).map_err(error)
    }
    fn fork_lai(
        &mut self,
        index: usize,
        keep: usize,
        gang: usize,
    ) -> PyResult<(usize, u64, Vec<i64>)> {
        self.0.fork_lai(index, keep, gang).map_err(error)
    }
    fn lai_results(&self) -> PyResult<Vec<core::LaiResult>> {
        self.0.lai_results().map_err(error)
    }
    fn small_option(&self, index: usize) -> PyResult<Option<(u64, usize, Vec<i64>)>> {
        self.0.small_option(index).map_err(error)
    }
    fn immediate(&self, index: usize) -> PyResult<([i64; 4], i8, bool)> {
        self.0.immediate(index).map_err(error)
    }
    fn results(&self) -> PyResult<Vec<([i64; 4], i8, bool)>> {
        self.0.results().map_err(error)
    }
    fn frame<'a>(&self, py: Python<'a>) -> Frame<'a> {
        let (data, actors, scores) = self.0.frame();
        (PyBytes::new(py, &data), actors, scores)
    }
    fn step<'a>(&mut self, py: Python<'a>, picks: Vec<usize>) -> PyResult<Frame<'a>> {
        py.detach(|| self.0.step(&picks)).map_err(error)?;
        Ok(self.frame(py))
    }
}

#[pyfunction]
fn arena(py: Python<'_>, params: &str, predict: Py<PyAny>) -> PyResult<String> {
    let p = serde_json::from_str(params).map_err(|e| PyValueError::new_err(e.to_string()))?;
    py.detach(move || {
        wuhan_mahjong::arena::run_student(
            &p,
            Box::new(move |x| {
                Python::attach(|py| {
                    predict
                        .call1(py, (PyBytes::new(py, x),))?
                        .extract::<usize>(py)
                })
                .map_err(|e| serde_json::json!({"code":"MODEL_ERROR","message":e.to_string()}))
            }),
        )
        .map(|v| v.to_string())
    })
    .map_err(error)
}
