# Loads the adapter dylib into this (Apple-signed) perl process and calls it.
use strict; use DynaLoader;
my $lib = DynaLoader::dl_load_file($ARGV[0], 0) or die DynaLoader::dl_error();
my $sym = DynaLoader::dl_find_symbol($lib, "noren_nowplaying") or die DynaLoader::dl_error();
my $xs = DynaLoader::dl_install_xsub("main::noren_nowplaying", $sym);
&$xs();
