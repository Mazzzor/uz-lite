// 在线更新（查询 GitHub 最新 Release）
// ---------- 在线更新（查询 GitHub 最新 Release） ----------
const UPDATE = {info:null, pending:null, error:'', checked:''};

function fmtUpdateSize(n) {
  if (!n) return '';
  return n >= 1048576 ? (n / 1048576).toFixed(1) + ' MB' : Math.max(1, Math.round(n / 1024)) + ' KB';
}

function setUpdateBadge(info) {
  const badge = $('#upd-badge');
  if (!badge) return;
  const show = !!(info && info.has_update);
  badge.hidden = !show;
  if (show) {
    badge.textContent = '↑ ' + info.latest;
    badge.title = '发现新版本 ' + info.latest + '，点击到设置里更新';
  }
}

// 返回 {…更新信息} 或 {error}，不抛异常：启动时的静默检查不该打断任何流程。
function checkUpdate() {
  if (UPDATE.pending) return UPDATE.pending;
  if (['downloading','applying'].includes(updateJob?.phase)) return Promise.resolve(updateJob.info);
  UPDATE.error = '';
  UPDATE.pending = Promise.resolve().then(() => invoke('update_check')).then(info => {
    if (!info?.latest || !info.current) throw new Error('版本信息不完整');
    if (updateJob && (!info.has_update || info.latest !== updateJob.info.latest ||
        info.asset_url !== updateJob.info.asset_url || info.asset_md5 !== updateJob.info.asset_md5)) updateJob = null;
    UPDATE.info = info;
    UPDATE.checked = new Date().toLocaleString('zh-CN', {hour12:false});
    setUpdateBadge(info);
    return info;
  }).catch(e => {
    UPDATE.error = String(e).replace(/^Error: /, '');
    return {error:UPDATE.error};
  }).finally(() => {
    UPDATE.pending = null;
    $('#upd-box')?.refresh?.();
  });
  $('#upd-box')?.refresh?.();
  return UPDATE.pending;
}

// Keep the download independent of the lifetime of the settings page.
let updateJob = null;

function paintUpdateJob() {
  const job = updateJob;
  const host = $('#upd-progress');
  if (!job || !host) return;
  const busy = job.phase === 'downloading' || job.phase === 'applying';
  $('#upd-check').disabled = busy;
  $('#upd-go').disabled = job.phase !== 'failed';
  if (!host.firstElementChild) {
    host.innerHTML = '<div id="upd-state" role="status"></div><div class="upd-bar"><i id="upd-fill"></i></div>';
  }
  const line = $('#upd-state');
  line.className = 'upd-line' + (job.error ? ' bad' : job.phase === 'ready' ? ' ok' : '');
  line.textContent = job.error || job.message;
  $('#upd-fill').style.width = job.percent + '%';
  if (job.phase === 'ready' && !$('#upd-apply')) {
    host.insertAdjacentHTML('beforeend',
      '<div class="upd-actions"><button class="mini" id="upd-apply">立即重启并更新</button></div>');
    $('#upd-apply').onclick = () => applyUpdate(job);
  }
  if ($('#upd-apply')) $('#upd-apply').disabled = busy;
}

async function applyUpdate(job) {
  if (job !== updateJob || job.phase !== 'ready') return;
  Object.assign(job, {phase:'applying', message:'正在重启并更新…', error:''});
  paintUpdateJob();
  try {
    await invoke('update_apply', {path:job.path});
    setUpdateBadge(null);
    toast('正在重启以完成更新…');
  } catch (e) {
    Object.assign(job, {phase:'ready', error:'无法自动重启：' + errText(e)});
    paintUpdateJob();
  }
}

async function startUpdate(info) {
  if (updateJob && updateJob.phase !== 'failed') return;
  const job = updateJob = {info, phase:'downloading', percent:0, message:'正在连接下载源…'};
  paintUpdateJob();
  let polling = false;
  const timer = setInterval(async () => {
    if (polling) return;
    polling = true;
    try {
      const st = await invoke('update_download_state');
      if (job !== updateJob || job.phase !== 'downloading') return;
      const total = st.total || 0;
      job.percent = total ? Math.min(100, st.downloaded / total * 100) : 0;
      if (st.phase === 'verifying') job.message = '正在校验…';
      else if (st.phase === 'downloading') job.message = '正在下载 ' + fmtUpdateSize(st.downloaded)
        + (total ? ' / ' + fmtUpdateSize(total) : '');
      paintUpdateJob();
    } catch {} finally { polling = false; }
  }, 300);
  try {
    if (!info.asset_url) throw new Error('该版本没有可下载的 exe 附件');
    job.path = await invoke('update_download', {
      url:info.asset_url, name:info.asset_name, size:info.asset_size || 0, md5:info.asset_md5 || null,
    });
    Object.assign(job, {phase:'ready', percent:100, message:'下载并校验完成，请点击下方按钮重启并更新'});
  } catch (e) {
    Object.assign(job, {phase:'failed', percent:0, error:'下载失败：' + errText(e)});
  } finally {
    clearInterval(timer);
    paintUpdateJob();
  }
}
