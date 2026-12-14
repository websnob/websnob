// websnob-upload.js — Browser-to-storage file upload component
// Initializes on page:load, finds [data-file-upload] elements

document.addEventListener('dom:load', initUploads);

function initUploads() {
  document.querySelectorAll('[data-file-upload]').forEach(initUploadField);
}

function initUploadField(fieldset) {
  if (fieldset._uploadInitialized) return;
  fieldset._uploadInitialized = true;

  const uploadUrl = fieldset.dataset.fileUploadUrl;
  const prefix = fieldset.dataset.fileUploadPrefix;
  const input = fieldset.querySelector('[data-file-upload-input]');
  const list = fieldset.querySelector('[data-file-upload-list]');

  if (!input || !list) return;

  // Single hidden input for newly uploaded blobs (JSON array of metadata objects)
  const blobsInput = document.createElement('input');
  blobsInput.type = 'hidden';
  blobsInput.name = 'new_file_blobs';
  blobsInput.setAttribute('data-type', 'json');
  blobsInput.value = '[]';
  fieldset.appendChild(blobsInput);

  function getBlobs() { return JSON.parse(blobsInput.value); }
  function setBlobs(blobs) { blobsInput.value = JSON.stringify(blobs); }

  // Single hidden input for existing attachment IDs (JSON array of id strings)
  const existingInput = document.createElement('input');
  existingInput.type = 'hidden';
  existingInput.name = 'existing_file_attachment_ids';
  existingInput.setAttribute('data-type', 'json');
  existingInput.value = JSON.stringify([...list.querySelectorAll('[data-existing-id]')].map(el => el.dataset.existingId));
  fieldset.appendChild(existingInput);

  function getExistingIds() { return JSON.parse(existingInput.value); }
  function setExistingIds(ids) { existingInput.value = JSON.stringify(ids); }

  // Handle remove buttons
  list.addEventListener('click', (e) => {
    const removeBtn = e.target.closest('[data-file-upload-remove]');
    if (removeBtn) {
      const item = removeBtn.closest('[data-file-upload-item]');
      const existingId = item.dataset.existingId;
      if (existingId) setExistingIds(getExistingIds().filter(id => id !== existingId));
      const blobName = item.dataset.blobName;
      if (blobName) setBlobs(getBlobs().filter(b => b.blob_name !== blobName));
      item.remove();
    }
  });

  input.addEventListener('change', async () => {
    const files = Array.from(input.files);
    input.value = '';

    for (const file of files) {
      const item = createFileItem(file.name);
      list.appendChild(item);

      try {
        // 1. Get presigned upload URL
        const resp = await fetch(uploadUrl, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ filename: file.name, prefix: prefix }),
        });

        if (!resp.ok) throw new Error('Failed to get upload URL');
        const { upload_url, blob_name, download_url } = await resp.json();

        // 2. Upload file directly to storage
        await uploadWithProgress(file, upload_url, item);

        // 3. Add blob metadata to the shared input
        const blob = { blob_name, original_filename: file.name, content_type: file.type || 'application/octet-stream', byte_size: file.size };
        setBlobs([...getBlobs(), blob]);
        item.dataset.blobName = blob_name;

        // Show success state with download link
        item.querySelector('[data-progress]').remove();
        const status = item.querySelector('[data-status]');
        status.outerHTML = `<a href="${download_url}" class="truncate max-w-xs hover:underline text-xs" data-no-fetch>${escapeHtml(file.name)}</a>`;
      } catch (err) {
        item.querySelector('[data-progress]')?.remove();
        item.querySelector('[data-status]').textContent = 'Failed';
        item.querySelector('[data-status]').classList.add('text-error');
        console.error('Upload error:', err);
      }
    }
  });
}

function uploadWithProgress(file, url, item) {
  return new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest();
    const progressBar = item.querySelector('[data-progress-bar]');

    xhr.upload.addEventListener('progress', (e) => {
      if (e.lengthComputable && progressBar) {
        const pct = Math.round((e.loaded / e.total) * 100);
        progressBar.style.width = pct + '%';
      }
    });

    xhr.addEventListener('load', () => {
      if (xhr.status >= 200 && xhr.status < 300) resolve();
      else reject(new Error(`Upload failed: ${xhr.status}`));
    });

    xhr.addEventListener('error', () => reject(new Error('Network error')));
    xhr.open('PUT', url);
    xhr.setRequestHeader('x-ms-blob-type', 'BlockBlob');
    xhr.setRequestHeader('Content-Type', file.type || 'application/octet-stream');
    xhr.send(file);
  });
}

function createFileItem(filename) {
  const div = document.createElement('div');
  div.setAttribute('data-file-upload-item', '');
  div.className = 'flex items-center gap-2 text-sm py-1';
  div.innerHTML = `
    <span data-status class="text-xs opacity-70">Uploading...</span>
    <div data-progress class="flex-1 max-w-32">
      <div class="w-full bg-base-200 rounded-full h-1.5">
        <div data-progress-bar class="bg-primary h-1.5 rounded-full transition-all" style="width: 0%"></div>
      </div>
    </div>
    <button type="button" data-file-upload-remove class="btn btn-xs btn-ghost text-error">✕</button>
  `;
  return div;
}

function escapeHtml(str) {
  const div = document.createElement('div');
  div.textContent = str;
  return div.innerHTML;
}
