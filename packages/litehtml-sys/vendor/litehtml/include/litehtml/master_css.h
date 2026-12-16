#ifndef LH_MASTER_CSS_H
#define LH_MASTER_CSS_H
namespace litehtml{ const char* const master_css = R"##(


html {
	display: block;
}

head {
	display: none
}

meta {
	display: none
}

title {
	display: none
}

link {
	display: none
}

style {
	display: none
}

script {
	display: none
}

body {
	display:block; 
	margin:8px; 
}

p {
	display:block; 
	margin-top:1__qem; 
	margin-bottom:1__qem;
}

b, strong {
	display:inline; 
	font-weight:bolder;
}

i, em, cite, var, dfn, address {

	font-style:italic;
}

ins, u {
	text-decoration:underline
}

del, s, strike {
	text-decoration:line-through
}

center 
{
	text-align:-webkit-center;
	display:block;
}

a:link
{
	text-decoration: underline;
	color: #00f;
	cursor: pointer;
}

h1, h2, h3, h4, h5, h6, div, address, main, search, details, summary, fieldset {
	display:block;
}

nobr {
	white-space: nowrap;
}

small {
	font-size: smaller;
}

big {
	font-size: larger;
}

h1 {
	font-weight:bold; 
	margin-top:0.67__qem; 
	margin-bottom:0.67__qem; 
	font-size: 2em;
}

h2 {
	font-weight:bold; 
	margin-top:0.83__qem; 
	margin-bottom:0.83__qem; 
	font-size: 1.5em;
}

h3 {
	font-weight:bold; 
	margin-top:1__qem; 
	margin-bottom:1__qem; 
	font-size:1.17em;
}

h4 {
	font-weight:bold; 
	margin-top:1.33__qem; 
	margin-bottom:1.33__qem
}

h5 {
	font-weight:bold; 
	margin-top:1.67__qem; 
	margin-bottom:1.67__qem;
	font-size:.83em;
}

h6 {
	font-weight:bold; 
	margin-top:2.33__qem; 
	margin-bottom:2.33__qem;
	font-size:.67em;
} 

br {
	display:inline-block;
}

br[clear="all"]
{
	clear:both;
}

br[clear="left"]
{
	clear:left;
}

br[clear="right"]
{
	clear:right;
}

span {
	display:inline
}

img {
	display: inline-block;
}

img[align="right"]
{
	float: right;
}

img[align="left"]
{
	float: left;
}

hr {
	display: block;
	color: gray;
	margin-top: 0.5em;
	margin-bottom: 0.5em;
	margin-left: auto;
	margin-right: auto;
	border-style: inset;
	border-width: 1px;
	overflow: hidden;
}


/***************** TABLES ********************/

table {
	display: table;
	border-collapse: separate;
	border-spacing: 2px;
	box-sizing: border-box;
	text-indent: 0;
}

tbody, tfoot, thead {
	display:table-row-group;
	vertical-align:middle;
	border-color: inherit;
}

thead {
	display:table-header-group;
}

tfoot {
	display:table-footer-group;
}

colgroup {
	display: table-column-group;
}

col {
	display: table-column;
}

tr {
	display: table-row;
	vertical-align: inherit;
	border-color: inherit;
}

td, th {
	display: table-cell;
	vertical-align: inherit;
	padding:1px;
}

th {
	font-weight: bold;
	text-align: -internal-center;
}

table[border] {
	border-style:outset;
}

table[border^="0"] {
	border-style:none;
}

table[border] > tr > td,
table[border] > tr > th,
table[border] > tbody > tr > td,
table[border] > tbody > tr > th,
table[border] > thead > tr > td,
table[border] > thead > tr > th,
table[border] > tfoot > tr > td,
table[border] > tfoot > tr > th {
	border-width:1px;
	border-style:inset;
	border-color:inherit;
}

table[bordercolor],
table[bordercolor] > tr > td,
table[bordercolor] > tr > th,
table[bordercolor] > tbody > tr > td,
table[bordercolor] > tbody > tr > th,
table[bordercolor] > thead > tr > td,
table[bordercolor] > thead > tr > th,
table[bordercolor] > tfoot > tr > td,
table[bordercolor] > tfoot > tr > th {
	border-style:solid;
}

table[border^="0"] > tr > td,
table[border^="0"] > tr > th,
table[border^="0"] > tbody > tr > td,
table[border^="0"] > tbody > tr > th,
table[border^="0"] > thead > tr > td,
table[border^="0"] > thead > tr > th,
table[border^="0"] > tfoot > tr > td,
table[border^="0"] > tfoot > tr > th {
	border-width:medium;
	border-style:none;
}

table[align=left] {
   float: left;
}

table[align=right] {
   float: right;
}

table[align=center] {
   margin-left: auto;
   margin-right: auto;
}

caption {
	display: table-caption;
}

td[nowrap], th[nowrap] {
	white-space:nowrap;
}

tt, code, kbd, samp {
	font-family: monospace
}

pre, xmp, plaintext, listing {
	display: block;
	font-family: monospace;
	white-space: pre;
	margin: 1__qem 0
}

/***************** LISTS ********************/

ul, menu, dir {
	display: block;
	list-style-type: disc;
	margin-top: 1__qem;
	margin-bottom: 1__qem;
	margin-left: 0;
	margin-right: 0;
	padding-left: 40px
}

ol {
	display: block;
	list-style-type: decimal;
	margin-top: 1__qem;
	margin-bottom: 1__qem;
	margin-left: 0;
	margin-right: 0;
	padding-left: 40px
}

li {
	display: list-item;
}

ul ul, ol ul {
	list-style-type: circle;
}

ol ol ul, ol ul ul, ul ol ul, ul ul ul {
	list-style-type: square;
}

dd {
	display: block;
	margin-left: 40px;
}

dl {
	display: block;
	margin-top: 1__qem;
	margin-bottom: 1__qem;
	margin-left: 0;
	margin-right: 0;
}

dt {
	display: block;
}

ol ul, ul ol, ul ul, ol ol {
	margin-top: 0;
	margin-bottom: 0
}

blockquote {
	display: block;
	margin-top: 1__qem;
	margin-bottom: 1__qem;
	margin-left: 40px;
	margin-right: 40px;
}

/*********** FORM ELEMENTS ************/

form {
	display: block;
	margin-top: 0__qem;
}

option {
	display: none;
}

input, textarea, keygen, select, button, isindex {
	margin: 0em;
	color: initial;
	line-height: normal;
	text-transform: none;
	text-indent: 0;
	text-shadow: none;
	display: inline-block;
}
input[type="hidden"] {
	display: none;
}


article, aside, footer, header, hgroup, nav, section 
{
	display: block;
}

sub {
	vertical-align: sub;
	font-size: smaller;
}

sup {
	vertical-align: super;
	font-size: smaller;
}

figure {
	display: block;
	margin-top: 1__qem;
	margin-bottom: 1__qem;
	margin-left: 40px;
	margin-right: 40px;
}

figcaption {
	display: block;
}

)##";

// Better Mail: what a page without a proper document type gets on top, as most old newsletters do.
// https://html.spec.whatwg.org/multipage/rendering.html#tables-2
const char* const quirks_css = R"##(

table {
	font-size: medium;
	font-weight: normal;
	font-style: normal;
	line-height: normal;
	white-space: normal;
	text-align: start;
}

img[align="left"] {
	margin-right: 3px;
}

img[align="right"] {
	margin-left: 3px;
}

)##"; }
#endif  // LH_MASTER_CSS_H
