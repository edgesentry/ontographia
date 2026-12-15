use ontographia_adapters::load_ontology;
use ontographia_core::emit::Dialect;
use ontographia_core::engine::Engine;
use ontographia_core::intent::Intent;
use ontographia_core::value_linking::{LookupQuery, ValueLookup};
use pyo3::conversion::IntoPyObject;
use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};
use pyo3::BoundObject;

#[pyclass]
struct PyEngine {
    inner: Engine,
}

struct PyValueLookup {
    callback: Py<PyAny>,
}

impl ValueLookup for PyValueLookup {
    fn count(&self, query: &LookupQuery) -> Result<u64, String> {
        Python::attach(|py| {
            let params_value = serde_json::Value::Object(query.params.clone());
            let params = json_to_py(py, &params_value).map_err(|err| err.to_string())?;
            let result = self
                .callback
                .call1(py, (query.cypher.clone(), params))
                .map_err(|err| err.to_string())?;
            result.extract::<u64>(py).map_err(|err| err.to_string())
        })
    }
}

#[pymethods]
impl PyEngine {
    #[staticmethod]
    fn load(path: &str) -> PyResult<Self> {
        let bytes = std::fs::read(path).map_err(|e| PyValueError::new_err(e.to_string()))?;
        let ontology =
            load_ontology(&bytes, Some(path)).map_err(|e| PyValueError::new_err(e.to_string()))?;
        Ok(Self {
            inner: Engine::new(ontology),
        })
    }

    #[staticmethod]
    #[pyo3(signature = (data, path_hint=None))]
    fn from_bytes(data: &[u8], path_hint: Option<&str>) -> PyResult<Self> {
        let ontology = load_ontology(data, path_hint)
            .map_err(|e| PyValueError::new_err(e.to_string()))?;
        Ok(Self {
            inner: Engine::new(ontology),
        })
    }

    fn intent_json_schema(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let schema = self.inner.intent_json_schema();
        json_to_py(py, &schema)
    }

    #[pyo3(signature = (intent, dialect=None))]
    fn build(&self, py: Python<'_>, intent: &Bound<'_, PyAny>, dialect: Option<&str>) -> PyResult<Py<PyAny>> {
        let intent_json = py_to_json(intent)?;
        let intent: Intent = serde_json::from_value(intent_json)
            .map_err(|e| PyValueError::new_err(e.to_string()))?;
        let dialect = parse_dialect(dialect)?;
        let emitted = self
            .inner
            .build(intent, dialect)
            .map_err(|e| PyValueError::new_err(e.to_string()))?;
        let dict = PyDict::new(py);
        dict.set_item("query", emitted.query)?;
        dict.set_item("params", json_to_py(py, &serde_json::to_value(&emitted.params).unwrap())?)?;
        Ok(dict.into_any().unbind())
    }

    /// Run the opt-in deterministic value-linking pass.
    ///
    /// `lookup` is called as `lookup(cypher, params) -> int`. Linking outcomes
    /// are returned as either {"intent", "repairs"} or {"error"}; malformed
    /// Python values still raise ValueError.
    fn link_values(
        &self,
        py: Python<'_>,
        intent: &Bound<'_, PyAny>,
        lookup: &Bound<'_, PyAny>,
    ) -> PyResult<Py<PyAny>> {
        if !lookup.is_callable() {
            return Err(PyValueError::new_err("lookup must be callable"));
        }
        let intent_json = py_to_json(intent)?;
        let intent: Intent = serde_json::from_value(intent_json)
            .map_err(|e| PyValueError::new_err(e.to_string()))?;
        let lookup_adapter = PyValueLookup {
            callback: lookup.clone().unbind(),
        };
        let dict = PyDict::new(py);
        match self.inner.link_values(intent, &lookup_adapter) {
            Ok(linked) => {
                let intent_value = serde_json::to_value(&linked.intent)
                    .map_err(|e| PyValueError::new_err(e.to_string()))?;
                let repairs_value = serde_json::to_value(&linked.repairs)
                    .map_err(|e| PyValueError::new_err(e.to_string()))?;
                dict.set_item("intent", json_to_py(py, &intent_value)?)?;
                dict.set_item("repairs", json_to_py(py, &repairs_value)?)?;
            }
            Err(error) => {
                let error_value = serde_json::to_value(&error)
                    .map_err(|e| PyValueError::new_err(e.to_string()))?;
                dict.set_item("error", json_to_py(py, &error_value)?)?;
            }
        }
        Ok(dict.into_any().unbind())
    }

    fn ontology_json(&self, py: Python<'_>) -> PyResult<Py<PyAny>> {
        let value = serde_json::to_value(self.inner.ontology())
            .map_err(|e| PyValueError::new_err(e.to_string()))?;
        json_to_py(py, &value)
    }
}

fn parse_dialect(dialect: Option<&str>) -> PyResult<Dialect> {
    dialect
        .unwrap_or("cypher25")
        .parse::<Dialect>()
        .map_err(PyValueError::new_err)
}

fn py_to_json(value: &Bound<'_, PyAny>) -> PyResult<serde_json::Value> {
    if value.is_none() {
        return Ok(serde_json::Value::Null);
    }
    if let Ok(s) = value.extract::<String>() {
        return Ok(serde_json::Value::String(s));
    }
    if let Ok(b) = value.extract::<bool>() {
        return Ok(serde_json::json!(b));
    }
    if let Ok(i) = value.extract::<i64>() {
        return Ok(serde_json::json!(i));
    }
    if let Ok(f) = value.extract::<f64>() {
        return Ok(serde_json::json!(f));
    }
    if let Ok(dict) = value.cast::<PyDict>() {
        let mut map = serde_json::Map::new();
        for (k, v) in dict.iter() {
            let key: String = k.extract()?;
            map.insert(key, py_to_json(&v)?);
        }
        return Ok(serde_json::Value::Object(map));
    }
    if let Ok(list) = value.extract::<Vec<Bound<'_, PyAny>>>() {
        let items: Result<Vec<_>, _> = list.iter().map(|v| py_to_json(v)).collect();
        return Ok(serde_json::Value::Array(items?));
    }
    Err(PyValueError::new_err("unsupported Python type for intent"))
}

fn json_to_py(py: Python<'_>, value: &serde_json::Value) -> PyResult<Py<PyAny>> {
    match value {
        serde_json::Value::Null => Ok(py.None()),
        serde_json::Value::Bool(b) => Ok(b
            .into_pyobject(py)
            .map_err(PyErr::from)?
            .into_any()
            .unbind()),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                Ok(i
                    .into_pyobject(py)
                    .map_err(PyErr::from)?
                    .into_any()
                    .unbind())
            } else if let Some(f) = n.as_f64() {
                Ok(f
                    .into_pyobject(py)
                    .map_err(PyErr::from)?
                    .into_any()
                    .unbind())
            } else {
                Ok(n.to_string()
                    .into_pyobject(py)
                    .map_err(PyErr::from)?
                    .into_any()
                    .unbind())
            }
        }
        serde_json::Value::String(s) => Ok(s
            .into_pyobject(py)
            .map_err(PyErr::from)?
            .into_any()
            .unbind()),
        serde_json::Value::Array(arr) => {
            let list = PyList::empty(py);
            for item in arr {
                list.append(json_to_py(py, item)?)?;
            }
            Ok(list.into_any().unbind())
        }
        serde_json::Value::Object(map) => {
            let dict = PyDict::new(py);
            for (k, v) in map {
                dict.set_item(k, json_to_py(py, v)?)?;
            }
            Ok(dict.into_any().unbind())
        }
    }
}

#[pymodule]
fn ontographia(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PyEngine>()?;
    m.add("Engine", m.getattr("PyEngine")?)?;
    Ok(())
}
