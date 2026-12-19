// Bounded fan-out keeps a slow source from delaying the others. The consumer
// owns the view's lifetime; navigation stops scheduling work for discarded views.
async function streamCatalog(sources, request, current, receive) {
  const queue = sources.filter(s => s.enabled);
  let cursor = 0;
  let completed = 0;
  let total = 0;
  let failed = 0;
  async function worker() {
    while (current() && cursor < queue.length) {
      const source = queue[cursor++];
      let items;
      try { items = await request(source.name); }
      catch { items = []; failed++; }
      if (!current()) return;
      total += items.length;
      receive(items, ++completed, queue.length, total);
    }
  }
  await Promise.all(Array.from({length: Math.min(queue.length, 6)}, worker));
  return {total, failed};
}

function sourceEditor(current, sources, commit) {
  const dialog = document.createElement('dialog');
  dialog.className = 'source-editor';
  dialog.setAttribute('aria-labelledby','editor-title');
  dialog.innerHTML = `<form>
    <h2 id="editor-title">${current ? '编辑' : '新增'}视频源</h2>
    <label>采集地址<input type="url" name="api" placeholder="请填写自己的 HTTP 或 HTTPS 接口地址" required autofocus></label>
    <label>接口格式<select name="format">
      <option value="auto">自动识别（推荐）</option>
      <option value="json">JSON</option>
      <option value="xml">XML</option>
    </select></label>
    <small id="format-tip">自动识别按接口实际返回的内容解析。</small>
    <label>显示名称<input name="label" placeholder="可选，默认显示源标识"></label>
    <label>源标识<input name="name" placeholder="留空则从地址生成"></label>
    <small>历史和收藏通过标识关联，保存后不能更改。</small>
    <label>分组<input name="group" placeholder="例如：常用、备用"></label>
    <p class="error" role="alert"></p>
    <footer><button type="button" class="chip" id="source-cancel">取消</button><button type="submit" class="chip">保存视频源</button></footer>
  </form>`;
  const form = dialog.querySelector('form');
  const fields = form.elements;
  const message = form.querySelector('.error');
  if (current) {
    for (const key of ['api','label','name','group']) fields.namedItem(key).value = current[key] || '';
    fields.namedItem('name').readOnly = true;
  }
  const picker = fields.namedItem('format');
  const apiInput = fields.namedItem('api');
  const infer = () => apiInput.value.match(/(?:\/at\/|[?&]at=)(xml|json)(?=\/|[?&#]|$)/i)?.[1]?.toLowerCase();
  const tip = () => {
    const hint = infer();
    if (HG.matches(apiInput.value.trim())) {
      picker.value = 'auto';
      form.querySelector('#format-tip').textContent = '已识别 HG 1.0.9 视频插件，使用内置适配器，不执行远程脚本。';
      return;
    }
    form.querySelector('#format-tip').textContent = picker.value === 'auto'
      ? (hint ? '地址标注为 ' + hint.toUpperCase() + '，将按实际响应识别。' : '按接口实际返回的内容解析。')
      : '使用 ' + picker.value.toUpperCase() + ' 解析。若返回其他格式，测速会显示原因。';
  };
  picker.value = current?.format || 'auto';
  picker.onchange = tip;
  apiInput.oninput = tip;
  tip();
  dialog.addEventListener('close', () => dialog.remove(), {once:true});
  form.querySelector('#source-cancel').onclick = () => dialog.close();
  form.onsubmit = async event => {
    event.preventDefault();
    if (form.inert) return;
    const value = key => fields.namedItem(key).value.trim();
    const api = value('api');
    if (!URL.canParse(api) || !/^https?:\/\//i.test(api)) {
      message.textContent = '请输入完整的 HTTP 或 HTTPS 地址。';
      return;
    }
    let name = current?.name || value('name') || new URL(api).host;
    // 同一主机的 JSON / XML 接口可分别添加，已有标识及其历史关联保持不变。
    if (!current && !value('name') && sources.some(s => s.name === name)) {
      const base = name + '-' + picker.value;
      name = base;
      for (let n=2; sources.some(s => s.name === name); n++) name = base + '-' + n;
    }
    if (sources.some(s => s !== current && s.api === api && (s.format || 'auto') === picker.value)) {
      message.textContent = '已存在相同地址和格式的视频源。';
      return;
    }
    if (name.includes('|') || sources.some(x => x !== current && x.name === name)) {
      message.textContent = '标识已存在或包含竖线，请换一个标识。';
      return;
    }
    form.inert = true;
    dialog.oncancel = e => e.preventDefault();
    try {
      await commit({ enabled:true, weight:sources.length, ...current,
        api, name, format:picker.value, label:value('label'), group:value('group') });
      dialog.close();
    } catch (err) {
      message.textContent = '保存失败：' + err;
    } finally {
      dialog.oncancel = null;
      form.inert = false;
    }
  };
  document.body.append(dialog);
  dialog.showModal();
}
