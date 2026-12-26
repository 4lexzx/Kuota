//! Reglas del negocio y base de datos local de Préstamos S/U.
//!
//! El dinero se maneja siempre en céntimos enteros (`i64`): los totales
//! cuadran exactos y nunca sobra ni falta S/ 0.01.

#[cfg(feature = "base")]
pub mod base;
pub mod calculo;
pub mod dinero;
pub mod fecha;
#[cfg(feature = "base")]
pub mod informes;
#[cfg(feature = "base")]
pub mod negocio;
#[cfg(feature = "base")]
pub mod respaldo;
