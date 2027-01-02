// Writes the licenses of everything in the released program into a text file.
// Usage: node write-license-notices.mjs <file>
//
// Needs `cargo-about`, the downloaded Rust packages and the installed web packages.

import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { basename, join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

if (process.argv.length !== 3) {
  console.error('usage: node write-license-notices.mjs <file>');
  process.exit(1);
}

const noticesFile = resolve(process.argv[2]);
process.chdir(join(import.meta.dirname, '..'));

const acceptedLicenses = readAcceptedLicenses();
const notices = [
  ...listRustPackages(),
  ...listStandardLibrary(),
  ...(await listWebPackages()),
];
writeFileSync(noticesFile, formatNotices(notices));

function readAcceptedLicenses() {
  const [, list] = readFileSync('about.toml', 'utf8').match(
    /^accepted = \[(.*?)\]/ms,
  );

  return [...list.matchAll(/"(.+?)"/g)].map(([, license]) => license);
}

function run(command, args, options) {
  return execFileSync(command, args, {
    encoding: 'utf8',
    stdio: ['pipe', 'pipe', 'inherit'],
    maxBuffer: Infinity,
    ...options,
  });
}

function listRustPackages() {
  const { licenses } = JSON.parse(
    run('cargo-about', [
      'generate',
      '--format=json',
      '--frozen',
      '--fail',
      '--config=about.toml',
      '--manifest-path=crates/server/Cargo.toml',
    ]),
  );

  return licenses.flatMap(({ id, source_path, text, used_by }) => {
    const names = used_by.map(({ crate }) => `${crate.name} ${crate.version}`);
    // only accepts `cargo-about`'s own text for Apache-2.0 because other licenses start with the
    // names of the authors
    if (!source_path && id !== 'Apache-2.0') {
      throw new Error(
        `can't find the text of the license '${id}' of '${names.join("', '")}'`,
      );
    }

    return names.map((name) => ({ name, license: id, text }));
  });
}

function listStandardLibrary() {
  const docs = join(run('rustc', ['--print=sysroot']).trim(), 'share/doc/rust');
  const [, version] = run('rustc', ['--version']).split(' ');
  // has the library's own files, but not all of the packages
  const libraryPage = readFileSync(
    join(docs, 'COPYRIGHT-library.html'),
    'utf8',
  );
  const packagesPage = readFileSync(join(docs, 'COPYRIGHT.html'), 'utf8');

  return [
    ...listLibraryFiles(
      libraryPage,
      join(docs, 'licenses'),
      `Rust standard library ${version}`,
    ),
    ...listLinkedPackages().flatMap((name) =>
      readPackageNotice(packagesPage, name),
    ),
  ];
}

/** Returns the licenses of the library's own files with all of their copyright lines. */
function listLibraryFiles(page, licensesDir, name) {
  const files = page.slice(
    page.indexOf('<h2 id="in-tree-files">'),
    page.indexOf('<h2 id="out-of-tree'),
  );
  const copyrights = new Map();

  for (const [, license, rest] of files.matchAll(
    /<b>License:<\/b> (.*?)<\/p>(.*?)(?=<b>License:|$)/gs,
  )) {
    for (const accepted of chooseLicenses(license, name)) {
      const lines = [...rest.matchAll(/<b>Copyright:<\/b> (.*?)<\/p>/g)].map(
        ([, holder]) => `Copyright ${decodeHtml(holder)}`,
      );
      copyrights.set(
        accepted,
        new Set([...(copyrights.get(accepted) ?? []), ...lines]),
      );
    }
  }

  if (copyrights.size === 0) {
    throw new Error(
      `can't find the licenses of '${name}' in Rust's COPYRIGHT-library.html`,
    );
  }

  return [...copyrights].flatMap(([license, lines]) =>
    license.split(' WITH ').map((part) => ({
      name,
      license,
      text: addCopyright(
        readFileSync(join(licensesDir, `${part}.txt`), 'utf8'),
        [...lines].join('\n'),
      ),
    })),
  );
}

function addCopyright(text, copyright) {
  const placeholder = /^Copyright \(c\) <year>.*$/m;
  if (placeholder.test(text)) {
    return text.replace(placeholder, () => copyright);
  }

  return /^\s*Copyright/m.test(text) ? text : `${copyright}\n\n${text}`;
}

/** Returns the packages that `rustc` links into every program, like `hashbrown-0.17.1`. */
function listLinkedPackages() {
  const ownCrates = [
    'alloc',
    'compiler_builtins',
    'core',
    'panic_unwind',
    'rustc_std_workspace_alloc',
    'rustc_std_workspace_core',
    'std',
    'std_detect',
    'unwind',
  ];
  const folder = mkdtempSync(join(tmpdir(), 'jacktv-licenses-'));

  try {
    const linkArguments = run(
      'rustc',
      ['--print=link-args', '-o', join(folder, 'program'), '-'],
      {
        input: 'fn main() {}',
      },
    );
    const libraries = [...linkArguments.matchAll(/"([^"]+)\.rlib"/g)].map(
      ([, path]) => path,
    );
    if (libraries.length === 0) {
      throw new Error(
        "can't find the standard library in the output of 'rustc'",
      );
    }

    return libraries
      .map((path) => ({ path, crate: basename(path).match(/^lib(.+)-/)[1] }))
      .filter(({ crate }) => !ownCrates.includes(crate))
      .map(({ path, crate }) => readPackageName(`${path}.rmeta`, crate));
  } finally {
    rmSync(folder, { recursive: true });
  }
}

// finds the version in the paths of the source files because `rustc` doesn't print it
function readPackageName(metadataFile, crate) {
  const name = crate.replaceAll('_', '[_-]');
  const path = readFileSync(metadataFile, 'latin1').match(
    new RegExp(`/(${name}-\\d+\\.\\d+\\.\\d+[^/]*)/`),
  );
  if (!path) {
    throw new Error(
      `can't find the version of '${crate}' in '${metadataFile}'`,
    );
  }

  return path[1];
}

function readPackageNotice(page, name) {
  const [, section] = page.split(`<h3>📦 ${name}</h3>`);
  if (!section) {
    throw new Error(
      `can't find the licenses of '${name}' in Rust's COPYRIGHT.html`,
    );
  }

  const [text] = section.split('<h3>');
  const [, expression] = text.match(/<b>License:<\/b> (.*?)<\/p>/);
  const files = [
    ...text.matchAll(
      /<code>([^<]+)<\/code><\/summary>\s*<pre>\n?(.*?)<\/pre>/gs,
    ),
  ];

  return chooseLicenses(expression, name).map((license) => {
    const file =
      files.find(([, title]) =>
        title.includes(license.split('-')[0].toUpperCase()),
      ) ?? files.find(([, title]) => /^(COPYING|LICENSE)(\.\w+)?$/.test(title));
    if (!file) {
      throw new Error(
        `can't find the text of the license '${license}' of '${name}'`,
      );
    }

    return {
      name: name.replace(/-(?=\d+\.)/, ' '),
      license,
      text: decodeHtml(file[2]),
    };
  });
}

async function listWebPackages() {
  const require = createRequire(resolve('web/package.json'));
  const { build } = await import(pathToFileURL(require.resolve('vite')));
  const fileName = 'licenses.json';
  const { output } = await build({
    root: 'web',
    logLevel: 'warn',
    build: { write: false, license: { fileName } },
  });
  const packages = JSON.parse(
    output.find((file) => file.fileName === fileName).source,
  );

  // Vite only lists packages with JavaScript in the page
  const tailwind = JSON.parse(
    readFileSync('web/node_modules/tailwindcss/package.json', 'utf8'),
  );
  packages.push({
    name: tailwind.name,
    version: tailwind.version,
    identifier: tailwind.license,
    text: readFileSync('web/node_modules/tailwindcss/LICENSE', 'utf8'),
  });

  return packages.flatMap(({ name, version, identifier, text }) => {
    if (!text) {
      throw new Error(`can't find the license text of '${name}'`);
    }

    return chooseLicenses(identifier ?? '', name).map((license) => ({
      name: `${name} ${version}`,
      license,
      text,
    }));
  });
}

/** Returns the first accepted license for each part of an expression like `(MIT OR Zlib) AND ISC`. */
function chooseLicenses(expression, name) {
  return expression.split(' AND ').map((part) => {
    const choices = part.replace(/[()]/g, '').split(/ OR |\//);
    const license = acceptedLicenses.find((accepted) =>
      choices.includes(accepted),
    );
    if (!license) {
      throw new Error(
        `the license '${expression}' of '${name}' isn't accepted in about.toml`,
      );
    }

    return license;
  });
}

function decodeHtml(html) {
  return html
    .replace(/<[^>]+>/g, '')
    .replace(/&#(\d+);/g, (_, code) => String.fromCodePoint(code));
}

function formatNotices(notices) {
  const texts = new Map();
  for (const { name, license, text } of notices) {
    // ignores line breaks and spaces because packages wrap the same text differently
    const key = text.replace(/\s+/g, ' ').trim();
    const entry = texts.get(key) ?? { names: new Set(), text };
    entry.names.add(`${name} (${license})`);
    texts.set(key, entry);
  }

  const sections = [...texts.values()]
    .map(({ names, text }) => {
      const body = text
        .replace(/\r/g, '')
        .replace(/[ \t]+$/gm, '')
        .replace(/^\n+|\n+$/g, '');

      return `${[...names].sort().join('\n')}\n\n${body}\n`;
    })
    .sort();

  return sections.join(`\n${'-'.repeat(80)}\n\n`);
}
