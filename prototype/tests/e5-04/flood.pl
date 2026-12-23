#!/usr/bin/perl
# flood.pl (ticket E5-04, step 11): connection floods from one client.
#
#   flood.pl HOST PORT burst N        N connections as fast as possible, each
#                                     closed after its greeting
#   flood.pl HOST PORT hold N RATE    N connections opened at RATE per second
#                                     and held open; then one more is tried,
#                                     then all are closed
# Prints the count of greetings by reply code.
use strict;
use warnings;
use IO::Socket::INET;
use Time::HiRes qw(sleep time);

my ($host, $port, $mode, $n, $rate) = @ARGV;
my (%codes, @held);
my $t0 = time;
sub open_one {
    my $s = IO::Socket::INET->new(PeerAddr => $host, PeerPort => $port, Timeout => 15)
        or return 'connect failed';
    my $l = <$s>;
    $l = 'no greeting' unless defined $l;
    $l =~ s/\r?\n$//;
    return ($l, $s);
}
for my $i (1 .. $n) {
    my ($l, $s) = open_one();
    my ($code) = $l =~ /^(\d{3})/;
    $codes{$code // $l}++;
    print "first $code: $l\n" if $code && $codes{$code} == 1;
    if ($mode eq 'burst') { if ($s) { print $s "QUIT\r\n"; close $s; } }
    else { push @held, $s if $s && $code && $code eq '220'; sleep(1 / $rate); }
}
printf "%s %d connections in %.1f s: %s\n", $mode, $n, time - $t0,
    join(', ', map { "$_ x$codes{$_}" } sort keys %codes);
if ($mode eq 'hold') {
    my ($l, $s) = open_one();
    print "one more while ", scalar(@held), " are held: $l\n";
    close $s if $s;
    for (@held) { print $_ "QUIT\r\n"; close $_; }
    print "released\n";
}
