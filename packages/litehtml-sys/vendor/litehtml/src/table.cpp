#include "html.h"
#include "table.h"
#include "element.h"
#include "render_item.h"
#include "document.h"
#include "types.h"
#include <algorithm>

void litehtml::table_grid::add_cell(const std::shared_ptr<render_item>& el)
{
	table_cell cell;
	cell.el = el;
	cell.colspan	= atoi(el->src_el()->get_attr("colspan", "1"));
	cell.rowspan	= atoi(el->src_el()->get_attr("rowspan", "1"));
	// https://html.spec.whatwg.org/#algorithm-for-processing-rows
	if(cell.colspan < 1 || cell.colspan > 1000) cell.colspan = 1;
	if(cell.rowspan < 0) cell.rowspan = 1;
	if(cell.rowspan == 0 || cell.rowspan > 65534) cell.rowspan = 65534;

	while( is_rowspanned( (int) m_cells.size() - 1, (int) m_cells.back().size() ) )
	{
		m_cells.back().emplace_back();
	}

	m_cells.back().push_back(cell);
	for(int i = 1; i < cell.colspan; i++)
	{
		table_cell empty_cell;
		m_cells.back().push_back(empty_cell);
	}
}


void litehtml::table_grid::begin_row(const std::shared_ptr<render_item>& row)
{
	std::vector<table_cell> r;
	m_cells.push_back(r);
	
	m_rows.emplace_back(row);
	const element* section = row->src_el()->parent().get();
	if(m_sections.empty() || m_sections.back().el != section)
	{
		m_sections.push_back({section, (int) m_rows.size() - 1, 0});
	}
	m_sections.back().end = (int) m_rows.size();
}


bool litehtml::table_grid::is_rowspanned( int r, int c )
{
	for(int row = r - 1; row >= m_sections.back().first; row--)
	{
		if(c < (int) m_cells[row].size())
		{
			if(m_cells[row][c].rowspan > 1)
			{
				if(m_cells[row][c].rowspan >= r - row + 1)
				{
					return true;
				}
			}
		}
	}
	return false;
}

int litehtml::table_grid::column_span(const element& column)
{
	return std::max(1, std::min(1000, atoi(column.get_attr("span", "1"))));
}

void litehtml::table_grid::finish()
{
	m_rows_count	= (int) m_cells.size();
	// Better Mail: column elements make columns even where no cell follows.
	m_cols_count	= 0;
	for(const auto& el : m_column_elements) m_cols_count += column_span(*el);
	for(auto& cell : m_cells)
	{
		m_cols_count = std::max(m_cols_count, (int) cell.size());
	}
	for(auto& cell : m_cells)
	{
		for(int j = (int) cell.size(); j < m_cols_count; j++)
		{
			table_cell empty_cell;
			cell.push_back(empty_cell);
		}
	}

	m_columns.assign(m_cols_count, table_column());

	// Better Mail: the heights that rows get from their own style and their cells'
	const auto constrain = [](table_row& row, const css_length& height)
	{
		if(height.is_predefined()) return;
		if(height.units() == css_units_percentage) row.percent = std::max(row.percent.value_or(0), height.val());
		else row.is_constrained = true;
	};
	for(const auto& section : m_sections)
	{
		for(int row = section.first; row < section.end; row++)
		{
			constrain(m_rows[row], m_rows[row].el_row->css().get_height());
			for(auto& own : m_cells[row])
			{
				if(!own.el) continue;
				own.rowspan = std::min(own.rowspan, section.end - row);
				if(own.rowspan <= 1) constrain(m_rows[row], own.el->css().get_height());
				else m_rows[row].starts_rowspan = true;
			}
		}
	}
}

litehtml::table_cell* litehtml::table_grid::cell( int t_col, int t_row )
{
	if(t_col >= 0 && t_col < m_cols_count && t_row >= 0 && t_row < m_rows_count)
	{
		return &m_cells[t_row][t_col];
	}
	return nullptr;
}

void litehtml::table_grid::clear()
{
	m_rows_count	= 0;
	m_cols_count	= 0;
	m_cells.clear();
	m_columns.clear();
	m_rows.clear();
	m_sections.clear();
}

void litehtml::table_grid::calc_horizontal_positions(pixel_t bdr_space_x, bool is_rtl)
{
	pixel_t left = bdr_space_x;
	for(int i = 0; i < m_cols_count; i++)
	{
		m_columns[i].left	= left;
		m_columns[i].right	= m_columns[i].left + m_columns[i].width;
		// Better Mail: a column without cells of its own has no spacing either.
		left = m_columns[i].right;
		if(i + 1 < m_cols_count && !m_columns[i + 1].is_merged) left += bdr_space_x;
	}
	if(!is_rtl) return;
	// Better Mail: the first column is on the right.
	const pixel_t width = left + bdr_space_x;
	for(auto& column : m_columns)
	{
		column.left = width - column.left - column.width;
		column.right = column.left + column.width;
	}
}

void litehtml::table_grid::calc_vertical_positions(pixel_t bdr_space_y)
{
	pixel_t top = bdr_space_y;
	for(auto& row : m_rows)
	{
		row.top		= top;
		row.bottom	= row.top + row.height;
		top = row.bottom + bdr_space_y;
	}
}

bool litehtml::table_grid::is_body(const table_section& section) const
{
	return !section.el || !is_one_of(section.el->css().get_display(), display_table_header_group, display_table_footer_group);
}

// No specification says how, so this follows Chromium.
void litehtml::table_grid::grow_rows(int first, int end, pixel_t height, const row_growth& how)
{
	if(first >= end) return;
	pixel_t rest = height;
	for(int i = first; i < end; i++)
	{
		rest -= m_rows[i].height;
		if(i > first) rest -= how.spacing;
	}
	if(rest <= 0) return;

	// Rows with a percentage come first.
	float percent_left = 100;
	pixel_t missing = 0;
	std::vector<pixel_t> asked(end - first, 0);
	for(int i = first; i < end && how.percent_base > 0; i++)
	{
		if(!m_rows[i].percent) continue;
		const float percent = std::min(*m_rows[i].percent, percent_left);
		percent_left -= percent;
		asked[i - first] = std::max((pixel_t) 0, how.percent_base * percent / 100 - m_rows[i].height);
		missing += asked[i - first];
	}
	if(missing > 0)
	{
		const pixel_t share = std::min((pixel_t) 1, rest / missing);
		for(int i = first; i < end; i++) m_rows[i].height += asked[i - first] * share;
		rest -= missing * share;
		if(rest <= 0) return;
	}

	const auto grow_evenly = [&](auto takes)
	{
		int count = 0;
		for(int i = first; i < end; i++) count += takes(i) ? 1 : 0;
		for(int i = first; i < end && count; i++)
		{
			if(takes(i)) m_rows[i].height += rest / (pixel_t) count;
		}
		return count > 0;
	};
	const auto grow_by_height = [&](auto takes)
	{
		pixel_t sum = 0;
		for(int i = first; i < end; i++) sum += takes(i) ? m_rows[i].height : 0;
		for(int i = first; i < end && sum > 0; i++)
		{
			if(takes(i)) m_rows[i].height += rest * (m_rows[i].height / sum);
		}
		return sum > 0;
	};
	const auto is_empty = [&](int i) { return m_rows[i].height <= 0; };
	const auto is_constrained = [&](int i) { return m_rows[i].is_constrained || (m_rows[i].percent && how.percent_base > 0); };

	if(how.is_for_cell && grow_evenly([&](int i) { return i > first && m_rows[i].starts_rowspan; })) return;
	if(grow_by_height([&](int i) { return !is_empty(i) && !is_constrained(i); })) return;
	if(how.is_for_cell)
	{
		if(!grow_by_height([&](int i) { return !is_empty(i); })) m_rows[end - 1].height += rest;
		return;
	}
	if(grow_evenly([&](int i) { return is_empty(i) && !is_constrained(i); })) return;
	if(grow_evenly(is_empty)) return;
	grow_by_height([](int) { return true; });
}

void litehtml::table_grid::calc_rows_height(pixel_t height, pixel_t spacing)
{
	row_growth how{0, true, spacing};

	// What the cells need, the shortest spans first
	struct spanning { int first; int end; pixel_t height; };
	std::vector<spanning> spans;
	for(int row = 0; row < m_rows_count; row++)
	{
		auto& own = m_rows[row];
		own.height = 0;
		const css_length& own_height = own.el_row->css().get_height();
		if(!own_height.is_predefined() && own_height.units() != css_units_percentage)
		{
			own.height = own.el_row->src_el()->get_document()->to_pixels(own_height, own.el_row->css().get_font_metrics(), 0);
		}
		own.baseline = 0;
		for(const auto& cell : m_cells[row])
		{
			if(cell.el && cell.el->is_baseline_cell()) own.baseline = std::max(own.baseline, cell.el->cell_baseline());
		}
		for(const auto& cell : m_cells[row])
		{
			if(!cell.el) continue;
			const pixel_t lowered = cell.el->is_baseline_cell() ? own.baseline - cell.el->cell_baseline() : 0;
			if(cell.rowspan <= 1) own.height = std::max(own.height, cell.el->height() + lowered);
			else spans.push_back({row, row + cell.rowspan, cell.el->height() + lowered});
		}
	}
	std::stable_sort(spans.begin(), spans.end(), [](const spanning& a, const spanning& b) { return a.end - a.first < b.end - b.first; });
	for(const auto& span : spans) grow_rows(span.first, span.end, span.height, how);

	// What the sections and the table add to that
	how.is_for_cell = false;
	const auto section_height = [&](const table_section& section)
	{
		pixel_t ret = 0;
		for(int i = section.first; i < section.end; i++) ret += m_rows[i].height + (i > section.first ? spacing : 0);
		return ret;
	};
	pixel_t rest = height;
	pixel_t bodies = 0;
	int bodies_count = 0;
	bool has_bodies = false;
	for(const auto& section : m_sections)
	{
		if(section.el)
		{
			const css_length& own_height = section.el->css().get_height();
			if(!own_height.is_predefined() && own_height.units() != css_units_percentage)
			{
				grow_rows(section.first, section.end, section.el->get_document()->to_pixels(own_height, section.el->css().get_font_metrics(), 0), how);
			}
		}
		has_bodies = has_bodies || is_body(section);
		rest -= section_height(section) + (section.first > 0 ? spacing : 0);
	}
	if(m_rows_count)
	{
		rest -= spacing * 2;
		how.percent_base = height - spacing * 2;
	}
	if(rest <= 0) return;
	for(const auto& section : m_sections)
	{
		if(has_bodies && !is_body(section)) continue;
		bodies += section_height(section);
		bodies_count++;
	}
	for(const auto& section : m_sections)
	{
		if(has_bodies && !is_body(section)) continue;
		const pixel_t own = section_height(section);
		grow_rows(section.first, section.end, own + (bodies > 0 ? rest * (own / bodies) : rest / (pixel_t) bodies_count), how);
	}
}
