#!/usr/bin/perl
# raw-smtp.pl (ticket E5-04): one SMTP session with exact bytes, for the
# cases swaks cannot express (commands before the greeting, SIZE, many
# recipients, bare line ends). Prints every reply line prefixed with "<- ".
#
#   raw-smtp.pl HOST PORT STEP...
#
# A STEP is a command line (sent with CRLF), or:
#   @FILE      send the bytes of FILE as they are, then read one reply
#   +FILE      send the bytes of FILE, read no reply
#   sleep:N    wait N seconds
#   repeat:N:CMD   send CMD N times (each "%d" replaced by 1..N), pipelined
#                  in groups of 50, and print a count of reply codes
use strict;
use warnings;
use IO::Socket::INET;

my ($host, $port, @steps) = @ARGV;
my $s = IO::Socket::INET->new(PeerAddr => $host, PeerPort => $port, Timeout => 30)
    or die "connect: $!\n";
$s->autoflush(1);

sub reply {
    my @lines;
    while (defined(my $l = <$s>)) {
        $l =~ s/\r?\n$//;
        push @lines, $l;
        last if $l =~ /^\d{3} /;
    }
    return @lines;
}
sub show { print "<- $_\n" for @_; }

show(reply());
for my $step (@steps) {
    if ($step =~ /^sleep:(\d+)$/) { sleep $1; next; }
    if ($step =~ /^([@+])(.+)$/) {
        open(my $f, '<:raw', $2) or die "$2: $!\n";
        local $/; my $data = <$f>; close $f;
        print $s $data;
        print "-> (", length($data), " bytes from $2)\n";
        show(reply()) if $1 eq '@';
        next;
    }
    if ($step =~ /^repeat:(\d+):(.*)$/) {
        my ($n, $cmd) = ($1, $2);
        my %codes;
        my $i = 1;
        while ($i <= $n) {
            my $end = $i + 49 > $n ? $n : $i + 49;
            for my $k ($i .. $end) { (my $c = $cmd) =~ s/%d/$k/g; print $s "$c\r\n"; }
            for my $k ($i .. $end) {
                my @r = reply();
                my ($code) = $r[-1] =~ /^(\d{3}[ -][0-9.]*)/;
                $codes{$code}++;
                print "<- ($k) $r[-1]\n" if $k == $n || $codes{$code} == 1;
            }
            $i = $end + 1;
        }
        print "== $cmd x$n: ", join(', ', map { "$_ => $codes{$_}" } sort keys %codes), "\n";
        next;
    }
    print $s "$step\r\n";
    print "-> $step\n";
    my @r = reply();
    show(@r);
    last unless @r;
}
close $s;
