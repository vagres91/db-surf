(L, C) => {
  const seen = (e) => e && e.isConnected && !e.disabled && !e.readOnly && e.getClientRects().length > 0 && getComputedStyle(e).visibility !== 'hidden';
  const put = (e, v) => {
    if (!seen(e) || v === undefined || v === null || v === '') return false;
    v = String(v);
    if (e.tagName === 'SELECT') {
      const o = [...e.options].find((o) => o.value === v || o.value === v.padStart(2, '0') || o.text.trim() === v || o.text.trim() === v.padStart(2, '0') || o.value.slice(-2) === v.slice(-2) && v.length === 4);
      if (!o) return false;
      e.value = o.value;
    } else {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(e, v);
    }
    for (const t of ['input', 'change']) e.dispatchEvent(new Event(t, { bubbles: true }));
    return true;
  };
  const all = (q) => [...document.querySelectorAll(q)].filter(seen);
  const text = (e) => /^(text|email|tel|)$/.test(e.type || '');
  let done = 0;
  if (L) {
    const p = all('input[type=password]').find((x) => x.autocomplete !== 'new-password') || all('input[type=password]')[0];
    let u = all('input[autocomplete=username]')[0];
    if (!u && p) { const ins = all('input'); for (let i = ins.indexOf(p) - 1; i >= 0; i--) if (text(ins[i])) { u = ins[i]; break; } }
    if (!u) u = all('input[type=email],input[name*=user i],input[name*=email i],input[id*=user i],input[id*=email i],input[name*=login i]').find(text);
    if (L.u && u && !u.value) done += put(u, L.u);
    if (p) done += put(p, L.p);
  }
  if (C) {
    const f = (ac, names) => all(`input[autocomplete~="${ac}"],select[autocomplete~="${ac}"]`)[0] || all('input,select').find((e) => names.test((e.name || '') + ' ' + (e.id || '') + ' ' + (e.placeholder || '')));
    const num = f('cc-number', /card.?num|cc.?num|kart.?no|cardnumber/i);
    done += put(num, C.number);
    done += put(f('cc-name', /name.?on.?card|card.?holder|cc.?name|kart.?sahib/i), C.name);
    const mm = String(C.month).padStart(2, '0'), yy = String(C.year);
    const exp = all('input[autocomplete~="cc-exp"]')[0] || all('input').find((e) => /exp(iry|iration)?(?!.*(month|year))|son.?kullanma/i.test((e.name || '') + ' ' + (e.id || '') + ' ' + (e.placeholder || '')) && e !== num);
    if (exp) done += put(exp, mm + '/' + yy.slice(-2));
    else {
      done += put(f('cc-exp-month', /exp.*(month|mm)|card.?month|ay\b/i), mm) || put(f('cc-exp-month', /exp.*(month|mm)/i), String(C.month));
      const y = f('cc-exp-year', /exp.*(year|yy)|card.?year|yil|yıl/i);
      if (y) done += put(y, y.maxLength === 2 ? yy.slice(-2) : yy) || put(y, yy.slice(-2));
    }
  }
  return done;
}
