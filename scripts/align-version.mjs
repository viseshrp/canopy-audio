import { execFileSync } from 'node:child_process';
import fs from 'node:fs';

const version = (process.argv[2] || process.env.RELEASE_VERSION || '').trim();
if (!/^[0-9]+\.[0-9]+\.[0-9]+([-.][0-9A-Za-z.]+)?$/.test(version)) {
  console.error(`Invalid SemVer version: "${version}"`);
  process.exit(1);
}

// 1. Align package.json & package-lock.json
if (process.platform === 'win32') {
  execFileSync(
    'cmd.exe',
    ['/d', '/s', '/c', `npm version --no-git-tag-version --allow-same-version ${version}`],
    { stdio: 'inherit' },
  );
} else {
  execFileSync('npm', ['version', '--no-git-tag-version', '--allow-same-version', version], {
    stdio: 'inherit',
  });
}

// 2. Align Cargo.toml [workspace.package] version
const cargoToml = fs.readFileSync('Cargo.toml', 'utf8');
const updated = cargoToml.replace(
  /(\[workspace\.package\][\s\S]*?version\s*=\s*")[^"]+(")/,
  `$1${version}$2`,
);
if (!updated.includes(`version = "${version}"`)) {
  console.error('Failed to update [workspace.package] version in Cargo.toml');
  process.exit(1);
}
fs.writeFileSync('Cargo.toml', updated, 'utf8');

// 3. Update ONLY the 3 local workspace crate entries in Cargo.lock directly
//    (deterministic, instant, works before crates.io index exists, zero third-party drift)
let cargoLock = fs.readFileSync('Cargo.lock', 'utf8');
for (const pkg of ['canopy-engine', 'mdr-core', 'os-bridge']) {
  const re = new RegExp(`(name = "${pkg}"\\r?\\nversion = ")[^"]+(")`);
  if (!re.test(cargoLock)) {
    console.error(`Failed to locate workspace package "${pkg}" in Cargo.lock`);
    process.exit(1);
  }
  cargoLock = cargoLock.replace(re, `$1${version}$2`);
}
fs.writeFileSync('Cargo.lock', cargoLock, 'utf8');

console.log(`Aligned npm and Cargo workspace versions to ${version}`);
