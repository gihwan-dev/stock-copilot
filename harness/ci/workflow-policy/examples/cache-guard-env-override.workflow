{
  "name": "example",
  "on": {
    "push": {
      "branches": [
        "**"
      ]
    }
  },
  "permissions": {
    "contents": "read"
  },
  "jobs": {
    "build": {
      "runs-on": "ubuntu-24.04-arm",
      "timeout-minutes": 30,
      "steps": [
        {
          "name": "checkout",
          "uses": "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1",
          "with": {
            "fetch-depth": 1,
            "persist-credentials": false
          }
        },
        {
          "name": "tools",
          "uses": "taiki-e/install-action@cfdb7ed4ccc7c7dce37759eae89dc5674b469b39",
          "with": {
            "tool": "just@1.59.0,cargo-nextest@0.9.151,cargo-deny@0.20.2,cargo-llvm-cov@0.9.1"
          }
        },
        {
          "name": "build cache guard",
          "id": "cache-guard",
          "run": "node harness/ci/build-cache.mjs guard",
          "env": {
            "GH_TOKEN": "${{ github.token }}",
            "CACHE_KEY": "refs/heads/merge/x-0123456789ab"
          }
        },
        {
          "name": "build cache",
          "id": "cache",
          "if": "steps.cache-guard.outputs.allowed == 'yes'",
          "uses": "actions/cache/restore@55cc8345863c7cc4c66a329aec7e433d2d1c52a9",
          "with": {
            "path": "~/.cargo/registry/index\n~/.cargo/registry/cache\n~/.cargo/git/db\n~/.cargo/bin/cargo-mutants\n~/.cargo/.crates.toml\n~/.cargo/.crates2.json\ntarget\napps/desktop/src-tauri/gen",
            "key": "macos-${{ hashFiles('Cargo.lock', 'rust-toolchain.toml', 'harness/ci/tools.json') }}-${{ github.sha }}",
            "restore-keys": "macos-${{ hashFiles('Cargo.lock', 'rust-toolchain.toml', 'harness/ci/tools.json') }}-"
          }
        },
        {
          "name": "build cache times",
          "if": "steps.cache-guard.outputs.allowed == 'yes'",
          "run": "node harness/ci/build-cache.mjs restore",
          "env": {
            "CACHE_KEY": "${{ steps.cache.outputs.cache-matched-key }}",
            "GH_TOKEN": "${{ github.token }}"
          }
        },
        {
          "name": "check",
          "run": "just linux-check",
          "env": {
            "SHA": "${{ github.sha }}"
          }
        }
      ]
    }
  }
}
