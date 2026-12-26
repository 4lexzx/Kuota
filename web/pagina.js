// Ejemplo de cuotas: la misma cuenta que hace la app, en céntimos.
const de = (id) => document.getElementById(id);
const soles = (c) => 'S/ ' + (c / 100).toLocaleString('en-US', { minimumFractionDigits: 2, maximumFractionDigits: 2 });
function calcular() {
  const monto = de('monto').value * 100, semanas = +de('semanas').value, tasa = +de('tasa').value;
  const interes = Math.round((monto * tasa * semanas) / 100);
  const total = monto + interes, cuota = Math.round(total / semanas);
  de('v-monto').value = 'S/ ' + (monto / 100).toLocaleString('en-US');
  de('v-semanas').value = semanas === 1 ? '1 semana' : semanas + ' semanas';
  de('v-tasa').value = tasa === 0 ? 'Sin interés' : tasa + '%';
  de('r-titulo').textContent = semanas === 1 ? '1 cuota de' : semanas + ' cuotas de';
  de('r-cuota').textContent = soles(cuota);
  de('r-capital').textContent = soles(monto);
  de('r-interes').textContent = soles(interes);
  de('r-total').textContent = soles(total);
  de('barra').style.setProperty('--parte', (monto / total) * 100 + '%');
}
for (const id of ['monto', 'semanas', 'tasa']) de(id).addEventListener('input', calcular);
calcular();

// Flechas de la galería.
const tira = de('tira');
const mover = (d) => tira.scrollBy({ left: d * tira.clientWidth * 0.7, behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' });
de('antes').addEventListener('click', () => mover(-1));
de('despues').addEventListener('click', () => mover(1));
const flechas = () => {
  de('antes').disabled = tira.scrollLeft < 8;
  de('despues').disabled = tira.scrollLeft + tira.clientWidth > tira.scrollWidth - 8;
};
tira.addEventListener('scroll', flechas, { passive: true });
addEventListener('resize', flechas);
flechas();
